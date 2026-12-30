// FOAR Reactive Runtime
// ---------------------
// Compiled, retained-DOM runtime for FOAR state-machine views.
//
// Design (vs. the original "rebuild everything on every event" runtime):
//   * Every render node is compiled ONCE into a Block that owns real DOM and a
//     list of bindings. An update re-evaluates bindings and touches the DOM only
//     when a value changed. No virtual DOM, no diffing of trees.
//   * State transitions swap only the transitioning view's subtree.
//   * `List` does keyed reconciliation (item.id / item.key / index): rows are
//     reused, moved with insertBefore, and disposed when gone (no leaks).
//   * Static styles become generated CSS classes (`@hover` -> real `:hover`);
//     only ternary styles stay inline, as bindings.
//   * Production modules carry expressions and effects compiled at build time,
//     so they run under a strict Content Security Policy (no `unsafe-eval`).
//   * One delegated listener per event type on the container.
//   * Store writes are batched: N effects in one tick => one flush (microtask).
//
// Also exported: createI18n({ locale, fallback, messages }) -> { t, locale, dir, setLocale }.
//
// Public API: createFoarRuntime(ast, container, callbacks) ->
//   { renderApp, flush, getSnapshot, forceStateTransition, invokeEffect,
//     call, getContext, setContext, getHost, setLocale, getLocale, destroy }
//
// callbacks: { onRender(snapshot), onEffect(info), onTransition(info), onEmit(info),
//              bindings: { [apiName]: async fn },  // external async bindings
//              i18n: { locale, fallback, messages: { [locale]: { [key]: msg } } },
//              asyncDelay: ms,                      // simulated latency when no binding
//              badges: true }                       // render dev-only state badges per view
//
// Built into every expression and effect:
//   t(key, params)  translated string. Messages use {name} placeholders; a
//                   message may be { zero?, one, two?, few?, many?, other }
//                   picked by Intl.PluralRules with params.count.
//   t_key(key)      returns key; marks a key kept as data and translated later.
//
// Accessibility: any element takes `label:` (aria-label), `role:`, and
// `aria: { expanded: x, selected: y, ... }`. Clickable rows/text get
// tabindex=0, role=button and Enter/Space activation automatically;
// `tab_index:` overrides (roving tabindex in lists).
//
// Drag and drop: `drag: payload` makes an element draggable (`drag_text:`
// adds text/plain for other apps); `-> on_drop(Effect)` makes a drop target
// whose effect receives the payload. While dragging, the source has class
// f4-drag-source and the hovered target f4-drop-over (`@drag-source {}` /
// `@drop-over {}` in styles). on_context_menu effects receive { x, y };
// Shift+right-click is left to the browser.

const EVENT_TYPES = ['click', 'dblclick', 'input', 'change', 'submit', 'keydown', 'contextmenu', 'focusout'];
const DRAG_TYPES = ['dragstart', 'dragover', 'dragleave', 'drop', 'dragend'];
const RTL = new Set(['ar', 'he', 'fa', 'ur', 'yi', 'ps', 'sd', 'ug', 'dv']);

// Every DOM event React exposes, as `-> on_snake_case(Effect)` (plus a `_capture`
// variant of each). [DOM type, bubbles]. Events that don't bubble (enter/leave,
// media, load/error, scroll, toggle) are caught in the capture phase and given to
// their exact target only, as React does. Keep in sync with DOM_EVENTS in
// src/parser.rs (test/tooling.test.js checks).
export const DOM_EVENTS = Object.freeze({
  // mouse
  on_click: ['click', true], on_double_click: ['dblclick', true], on_context_menu: ['contextmenu', true],
  on_mouse_down: ['mousedown', true], on_mouse_up: ['mouseup', true], on_mouse_move: ['mousemove', true],
  on_mouse_over: ['mouseover', true], on_mouse_out: ['mouseout', true],
  on_mouse_enter: ['mouseenter', false], on_mouse_leave: ['mouseleave', false],
  on_aux_click: ['auxclick', true],
  // pointer
  on_pointer_down: ['pointerdown', true], on_pointer_up: ['pointerup', true], on_pointer_move: ['pointermove', true],
  on_pointer_cancel: ['pointercancel', true], on_pointer_over: ['pointerover', true], on_pointer_out: ['pointerout', true],
  on_pointer_enter: ['pointerenter', false], on_pointer_leave: ['pointerleave', false],
  on_got_pointer_capture: ['gotpointercapture', true], on_lost_pointer_capture: ['lostpointercapture', true],
  // touch, wheel, scroll
  on_touch_start: ['touchstart', true], on_touch_move: ['touchmove', true], on_touch_end: ['touchend', true], on_touch_cancel: ['touchcancel', true],
  on_wheel: ['wheel', true], on_scroll: ['scroll', false], on_scroll_end: ['scrollend', false],
  // keyboard
  on_key_down: ['keydown', true], on_key_up: ['keyup', true], on_key_press: ['keypress', true],
  on_enter: ['keydown', true], // FOAR: Enter only (not while composing)
  // focus (bubbling, like React's onFocus/onBlur)
  on_focus: ['focusin', true], on_blur: ['focusout', true],
  // forms
  on_input: ['input', true], on_before_input: ['beforeinput', true], on_change: ['change', true],
  on_submit: ['submit', true], on_reset: ['reset', true], on_invalid: ['invalid', false], on_select: ['select', true],
  // clipboard, composition
  on_copy: ['copy', true], on_cut: ['cut', true], on_paste: ['paste', true],
  on_composition_start: ['compositionstart', true], on_composition_update: ['compositionupdate', true], on_composition_end: ['compositionend', true],
  // drag and drop (on_drag_start / on_drag_end / on_drop carry FOAR's in-app `drag:` payload)
  on_drag_start: ['dragstart', true], on_drag_end: ['dragend', true], on_drop: ['drop', true],
  on_drag: ['drag', true], on_drag_enter: ['dragenter', true], on_drag_leave: ['dragleave', true], on_drag_over: ['dragover', true],
  // images and other resources
  on_load: ['load', false], on_error: ['error', false],
  // media (Video, Audio)
  on_abort: ['abort', false], on_can_play: ['canplay', false], on_can_play_through: ['canplaythrough', false],
  on_duration_change: ['durationchange', false], on_emptied: ['emptied', false], on_encrypted: ['encrypted', false],
  on_ended: ['ended', false], on_loaded_data: ['loadeddata', false], on_loaded_metadata: ['loadedmetadata', false],
  on_load_start: ['loadstart', false], on_pause: ['pause', false], on_play: ['play', false], on_playing: ['playing', false],
  on_progress: ['progress', false], on_rate_change: ['ratechange', false], on_seeked: ['seeked', false], on_seeking: ['seeking', false],
  on_stalled: ['stalled', false], on_suspend: ['suspend', false], on_time_update: ['timeupdate', false],
  on_volume_change: ['volumechange', false], on_waiting: ['waiting', false],
  // animations and transitions
  on_animation_start: ['animationstart', true], on_animation_end: ['animationend', true], on_animation_iteration: ['animationiteration', true],
  on_animation_cancel: ['animationcancel', true],
  on_transition_start: ['transitionstart', true], on_transition_end: ['transitionend', true],
  on_transition_run: ['transitionrun', true], on_transition_cancel: ['transitioncancel', true],
  // <details>, popovers
  on_toggle: ['toggle', false], on_before_toggle: ['beforetoggle', false],
  // <dialog> (on a Dialog, on_close runs when Escape asks it to close)
  on_cancel: ['cancel', false], on_close: ['close', false],
  // FOAR: the element's size changed (ResizeObserver, applied before the next paint)
  on_resize: ['resize', false],
});
const EVENT_MAP = Object.fromEntries(Object.entries(DOM_EVENTS).map(([k, [t]]) => [k, t]));
const NON_BUBBLING = new Set(Object.values(DOM_EVENTS).filter(([, b]) => !b).map(([t]) => t));
// React registers these as passive listeners too: prevent_default() has no effect on them.
const PASSIVE = new Set(['touchstart', 'touchmove', 'wheel']);
/** `on_click_capture` → { base: 'on_click', capture: true } */
function eventName(name) {
  if (name.endsWith('_capture') && DOM_EVENTS[name.slice(0, -8)]) return { base: name.slice(0, -8), capture: true };
  return { base: name, capture: false };
}

/**
 * The event object effects receive: React's SyntheticEvent fields in FOAR's
 * snake_case, read lazily from the native event.
 */
function foarEvent(e, el) {
  let stopped = false;
  const n = e;
  const out = {
    type: n.type,
    native: n,
    target: el,
    timestamp: n.timeStamp,
    get key() { return n.key; }, get code() { return n.code; }, get repeat() { return n.repeat; },
    get alt_key() { return n.altKey; }, get ctrl_key() { return n.ctrlKey; }, get meta_key() { return n.metaKey; }, get shift_key() { return n.shiftKey; },
    get is_composing() { return n.isComposing; },
    get client_x() { return n.clientX; }, get client_y() { return n.clientY; },
    get x() { return n.clientX; }, get y() { return n.clientY; },
    get page_x() { return n.pageX; }, get page_y() { return n.pageY; },
    get screen_x() { return n.screenX; }, get screen_y() { return n.screenY; },
    get offset_x() { return n.offsetX; }, get offset_y() { return n.offsetY; },
    get movement_x() { return n.movementX; }, get movement_y() { return n.movementY; },
    get button() { return n.button; }, get buttons() { return n.buttons; }, get detail() { return n.detail; },
    get pointer_id() { return n.pointerId; }, get pointer_type() { return n.pointerType; }, get is_primary() { return n.isPrimary; },
    get pressure() { return n.pressure; }, get tilt_x() { return n.tiltX; }, get tilt_y() { return n.tiltY; },
    get width() { return n.width ?? el?.getBoundingClientRect?.().width; }, get height() { return n.height ?? el?.getBoundingClientRect?.().height; },
    get delta_x() { return n.deltaX; }, get delta_y() { return n.deltaY; }, get delta_z() { return n.deltaZ; }, get delta_mode() { return n.deltaMode; },
    get touches() { return n.touches ? [...n.touches].map(touchOf) : undefined; },
    get changed_touches() { return n.changedTouches ? [...n.changedTouches].map(touchOf) : undefined; },
    get data() { return n.data ?? n.clipboardData?.getData('text/plain'); },
    get input_type() { return n.inputType; },
    get value() { return el && 'value' in el ? el.value : undefined; },
    get checked() { return el && 'checked' in el ? el.checked : undefined; },
    get selection_start() { return el?.selectionStart; }, get selection_end() { return el?.selectionEnd; },
    get scroll_top() { return el?.scrollTop; }, get scroll_left() { return el?.scrollLeft; },
    get animation_name() { return n.animationName; }, get property_name() { return n.propertyName; }, get elapsed_time() { return n.elapsedTime; },
    get current_time() { return el?.currentTime; }, get duration() { return el?.duration; }, get paused() { return el?.paused; },
    get volume() { return el?.volume; }, get muted() { return el?.muted; }, get playback_rate() { return el?.playbackRate; },
    get open() { return n.newState ? n.newState === 'open' : el?.open; },
    get default_prevented() { return n.defaultPrevented; },
    get propagation_stopped() { return stopped; },
    prevent_default() { n.preventDefault?.(); },
    stop_propagation() { stopped = true; n.stopPropagation?.(); },
  };
  return out;
}
const touchOf = (t) => ({ id: t.identifier, client_x: t.clientX, client_y: t.clientY, page_x: t.pageX, page_y: t.pageY });
const EMPTY = Object.freeze({});
const EMPTY_LOCALS = Object.freeze(Object.create(null));
const UNSET = Symbol('unset');
const SVG_NS = 'http://www.w3.org/2000/svg';
const RESTRICTED_HTML_PARENTS = new Set(['SELECT', 'OPTGROUP', 'TABLE', 'THEAD', 'TBODY', 'TFOOT', 'TR', 'UL', 'OL', 'SVG', 'G', 'DEFS']);
const SSR_RESTRICTED_TAGS = new Set(['Select', 'Table', 'Thead', 'Tbody', 'Tfoot', 'Tr', 'Ul', 'Ol', 'Svg', 'G', 'Defs']);

// Built-in transpiler runtime helpers for Rust idioms (.contains, .is_empty, let mut clone)
function __f4Contains(col, item) {
  if (col == null) return false;
  if (typeof col === 'string' || Array.isArray(col)) return col.includes(item);
  if (typeof col.has === 'function') return col.has(item);
  if (typeof col === 'object') return Object.prototype.hasOwnProperty.call(col, item);
  return false;
}
function __f4IsEmpty(col) {
  if (col == null) return true;
  if (typeof col === 'string' || Array.isArray(col)) return col.length === 0;
  if (typeof col.size === 'number') return col.size === 0;
  if (typeof col === 'object') return Object.keys(col).length === 0;
  return !col;
}
function __f4Clone(v) {
  if (v === null || typeof v !== 'object') return v;
  if (typeof structuredClone === 'function') {
    try { return structuredClone(v); } catch {}
  }
  return Array.isArray(v) ? v.slice() : Object.assign({}, v);
}

const SEMANTIC_LEAF_TAGS = Object.freeze({
  Span: ['span', 'f4-span'],
  P: ['p', 'f4-p'],
  Code: ['code', 'f4-code'],
  Pre: ['pre', 'f4-pre'],
  Label: ['label', 'f4-label'],
  Li: ['li', 'f4-li'],
  Summary: ['summary', 'f4-summary'],
  Th: ['th', 'f4-th'],
  Td: ['td', 'f4-td'],
});
const SEMANTIC_BOX_TAGS = Object.freeze({
  Ul: ['ul', 'f4-ul'],
  Ol: ['ol', 'f4-ol'],
  Header: ['header', 'f4-header'],
  Nav: ['nav', 'f4-nav'],
  Main: ['main', 'f4-main'],
  Aside: ['aside', 'f4-aside'],
  Footer: ['footer', 'f4-footer'],
  Section: ['section', 'f4-section'],
  Article: ['article', 'f4-article'],
  Details: ['details', 'f4-details'],
  Table: ['table', 'f4-table'],
  Thead: ['thead', 'f4-thead'],
  Tbody: ['tbody', 'f4-tbody'],
  Tfoot: ['tfoot', 'f4-tfoot'],
  Tr: ['tr', 'f4-tr'],
});
const SVG_CHILD_TAGS = Object.freeze({
  Path: 'path', SvgPath: 'path',
  Circle: 'circle', SvgCircle: 'circle',
  Rect: 'rect', SvgRect: 'rect',
  Line: 'line', SvgLine: 'line',
  Polyline: 'polyline', SvgPolyline: 'polyline',
  Polygon: 'polygon', SvgPolygon: 'polygon',
  G: 'g', SvgGroup: 'g',
  Defs: 'defs', SvgDefs: 'defs',
  Use: 'use', SvgUse: 'use',
  SvgText: 'text',
});
const SVG_ATTR_MAP = Object.freeze({
  d: 'd', fill: 'fill', stroke: 'stroke', stroke_width: 'stroke-width',
  stroke_linecap: 'stroke-linecap', stroke_linejoin: 'stroke-linejoin',
  opacity: 'opacity', transform: 'transform', fill_rule: 'fill-rule',
  clip_rule: 'clip-rule', clip_path: 'clip-path',
  cx: 'cx', cy: 'cy', r: 'r', x: 'x', y: 'y', rx: 'rx', ry: 'ry',
  width: 'width', height: 'height', x1: 'x1', y1: 'y1', x2: 'x2', y2: 'y2',
  points: 'points', href: 'href', dx: 'dx', dy: 'dy',
  font_size: 'font-size', text_anchor: 'text-anchor', dominant_baseline: 'dominant-baseline',
});

const normalizedPrograms = new WeakSet();
function normalizeNode(n) {
  if (!n || typeof n !== 'object') return;
  if (!n.args) n.args = EMPTY_ARRAY;
  if (!n.namedArgs) n.namedArgs = EMPTY;
  if (!n.children) n.children = EMPTY_ARRAY;
  if (!n.events) n.events = EMPTY;
  if (n.style && !n.style.dynamic) n.style.dynamic = EMPTY_ARRAY;
  for (let i = 0; i < n.children.length; i++) normalizeNode(n.children[i]);
  if (n.elseChildren) for (let i = 0; i < n.elseChildren.length; i++) normalizeNode(n.elseChildren[i]);
  if (n.arms) {
    for (let i = 0; i < n.arms.length; i++) {
      const ch = n.arms[i].children;
      if (ch) for (let j = 0; j < ch.length; j++) normalizeNode(ch[j]);
    }
  }
}
function normalizeEffectBody(e) {
  if (!e || typeof e !== 'object') return;
  if (!e.transitions) e.transitions = EMPTY_ARRAY;
  if (!e.emissions) e.emissions = EMPTY_ARRAY;
  if (!e.params) e.params = EMPTY_ARRAY;
}
function normalizeState(s) {
  if (!s || typeof s !== 'object') return;
  if (!s.render) s.render = EMPTY_ARRAY;
  if (!s.effects) s.effects = EMPTY_ARRAY;
  if (!s.params) s.params = EMPTY_ARRAY;
  if (!s.keyHandlers) s.keyHandlers = EMPTY_ARRAY;
  if (!s.subscriptions) s.subscriptions = EMPTY_ARRAY;
  for (let i = 0; i < s.render.length; i++) normalizeNode(s.render[i]);
  for (let i = 0; i < s.effects.length; i++) normalizeEffectBody(s.effects[i]);
  if (s.onEnter) normalizeEffectBody(s.onEnter);
  if (s.onExit) normalizeEffectBody(s.onExit);
  if (s.onError) normalizeEffectBody(s.onError);
  if (s.onUnmount) normalizeEffectBody(s.onUnmount);
  for (let i = 0; i < s.keyHandlers.length; i++) normalizeEffectBody(s.keyHandlers[i].body);
  for (let i = 0; i < s.subscriptions.length; i++) normalizeEffectBody(s.subscriptions[i].body);
}
function normalizeCompactAst(ast) {
  if (!ast || typeof ast !== 'object' || normalizedPrograms.has(ast)) return ast;
  normalizedPrograms.add(ast);
  for (const c of ast.contexts || EMPTY_ARRAY) {
    if (!c.stores) c.stores = EMPTY_ARRAY;
    if (!c.derived) c.derived = EMPTY_ARRAY;
    if (!c.effects) c.effects = EMPTY_ARRAY;
    if (!c.subscriptions) c.subscriptions = EMPTY_ARRAY;
    if (!c.regions) c.regions = EMPTY_ARRAY;
    for (let i = 0; i < c.effects.length; i++) normalizeEffectBody(c.effects[i]);
    for (let i = 0; i < c.subscriptions.length; i++) normalizeEffectBody(c.subscriptions[i].body);
    for (const r of c.regions) for (const s of r.states || EMPTY_ARRAY) normalizeState(s);
  }
  for (const v of ast.views || EMPTY_ARRAY) {
    if (v.style && !v.style.dynamic) v.style.dynamic = EMPTY_ARRAY;
    if (!v.params) v.params = EMPTY_ARRAY;
    if (!v.stores) v.stores = EMPTY_ARRAY;
    if (!v.derived) v.derived = EMPTY_ARRAY;
    if (!v.uses) v.uses = EMPTY_ARRAY;
    if (!v.animations) v.animations = EMPTY_ARRAY;
    if (!v.regions) v.regions = EMPTY_ARRAY;
    if (v.onUnmount) normalizeEffectBody(v.onUnmount);
    for (const s of v.states || EMPTY_ARRAY) normalizeState(s);
    for (const r of v.regions) for (const s of r.states || EMPTY_ARRAY) normalizeState(s);
  }
  return ast;
}

const BASE_CSS = [
  ':where(.f4-row){display:flex;flex-direction:row;gap:10px;align-items:center}',
  ':where(.f4-column){display:flex;flex-direction:column;gap:10px;align-items:stretch}',
  ':where(.f4-list:not([role]):not([aria-label])){display:contents}',
  ':where(.f4-heading){margin:0;font-weight:650;line-height:1.25}',
  ':where(.f4-button){cursor:pointer;transition:background-color 140ms ease-out,border-color 140ms ease-out,color 140ms ease-out,transform 100ms ease-out}',
  ':where(.f4-button:active:not(:disabled)){transform:scale(.98)}',
  ':where(.f4-button:disabled){opacity:.48;cursor:not-allowed}',
  '.f4-text[data-clickable],.f4-text.f4-clickable{cursor:pointer}',
  // WCAG 2.4.7: a visible keyboard focus ring (zero specificity: any app style wins);
  // Highlight follows the system colours, including Windows High Contrast
  ':where(.f4-view-host :focus-visible){outline:2px solid Highlight;outline-offset:2px}',
  // text for screen readers only (live regions, hidden labels)
  '.f4-sr-only{position:absolute;width:1px;height:1px;margin:-1px;padding:0;border:0;overflow:hidden;clip-path:inset(50%);white-space:nowrap}',
  ':where(.f4-dialog){border:0;border-radius:12px;padding:20px;max-width:min(560px,calc(100vw - 32px))}',
  ':where(.f4-dialog[open]){animation:f4-dialog-in 160ms cubic-bezier(.16,1,.3,1)}',
  ':where(.f4-dialog)::backdrop{background:rgba(0,0,0,.4)}',
  ':where(.f4-dialog[open])::backdrop{animation:f4-fade-in 140ms ease-out}',
  ':where(.f4-spinner-ring){width:16px;height:16px;border-radius:999px;border:2px solid currentColor;border-top-color:transparent;animation:f4-spin .75s linear infinite}',
  '@keyframes f4-dialog-in{from{opacity:0;transform:scale(.97) translateY(4px)}to{opacity:1;transform:none}}',
  '@keyframes f4-fade-in{from{opacity:0}to{opacity:1}}',
  '@keyframes f4-spin{to{transform:rotate(360deg)}}',
].join('\n');
// WCAG 2.3.3: people who ask their OS for less motion get (almost) none.
// createFoarRuntime(..., { reducedMotion: false }) leaves animations alone.
const REDUCED_MOTION_CSS =
  '@media (prefers-reduced-motion: reduce){:where(.f4-view-host) *,:where(.f4-view-host) *::before,:where(.f4-view-host) *::after{animation-duration:.01ms!important;animation-iteration-count:1!important;transition-duration:.01ms!important;scroll-behavior:auto!important}}';
const baseCss = (opts = {}) => (opts.reducedMotion === false ? BASE_CSS : `${BASE_CSS}\n${REDUCED_MOTION_CSS}`);

let runtimeCounter = 0;
const random_uuid = () => Math.random().toString(36).slice(2, 9);

// ---------------------------------------------------------------------------
// Expression & effect compilation
// ---------------------------------------------------------------------------
const exprCache = new Map();
const compileErrors = new Set();

/**
 * Attach functions emitted by `foar build --format js` to a program object.
 * The functions are normal module code, compiled by the browser while loading
 * the module; the runtime never has to create code dynamically for them.
 */
export function attachPrecompiled(program, compiled) {
  normalizeCompactAst(program);
  Object.defineProperty(program, '__foarCompiled', {
    value: compiled || {}, configurable: true, enumerable: false, writable: false,
  });
  return program;
}

function dedupe(names) {
  const out = [];
  const seen = new Set();
  for (const n of names) {
    if (!seen.has(n)) {
      seen.add(n);
      out.push(n);
    }
  }
  return out;
}

const EMPTY_SET = Object.freeze(new Set());
const EMPTY_ARRAY = Object.freeze([]);
const STAR_SET = Object.freeze(new Set(['*']));
const ROUTE_SET = Object.freeze(new Set(['route']));
const NOOP = () => {};
const IDX_STR = Array.from({ length: 64 }, (_, i) => String(i));
const idxStr = (i) => (i < 64 ? IDX_STR[i] : String(i));
const depsCache = new Map();
const staticStrCache = new Map();

function staticStringLiteral(expr) {
  if (!expr || expr.length < 2 || expr.charCodeAt(0) !== 34 || expr.charCodeAt(expr.length - 1) !== 34) return null;
  let s = staticStrCache.get(expr);
  if (s !== undefined) return s;
  try {
    s = JSON.parse(expr);
    if (typeof s !== 'string') s = null;
  } catch {
    s = null;
  }
  staticStrCache.set(expr, s);
  return s;
}

// The compiler already emits JavaScript expressions. For invalidation we only
// need a conservative dependency set: extra names cause an inexpensive update;
// missing one would be incorrect. Property names and words in strings are
// therefore intentionally retained.Cached once per unique expression string.
/**
 * `data: { user_id: 1 }` → "data-user-id" (and `aria: { …}` → "aria-…").
 * Keys can come from runtime data, so anything that isn't a plain attribute
 * name gives null and is skipped: on the server an unchecked name would let a
 * key inject HTML, and in the browser setAttribute would throw.
 */
function prefixedAttr(prefix, key) {
  const name = `${prefix}-${String(key).replace(/_/g, '-')}`.toLowerCase();
  return /^[a-z]+-[a-z0-9][a-z0-9-]*$/.test(name) ? name : null;
}

function exprDeps(expr) {
  const key = String(expr || '');
  let cached = depsCache.get(key);
  if (cached) return cached;
  const matches = key.match(/[A-Za-z_$][\w$]*/g);
  cached = matches && matches.length ? Object.freeze(new Set(matches)) : EMPTY_SET;
  depsCache.set(key, cached);
  return cached;
}
function mergeDeps(...sets) {
  let single = null;
  let count = 0;
  for (const set of sets) {
    if (!set || set.size === 0) continue;
    if (set === STAR_SET || set.has('*')) return STAR_SET;
    single = set;
    count++;
  }
  if (count === 0) return EMPTY_SET;
  if (count === 1) return single;
  const out = new Set();
  for (const set of sets) if (set) for (const name of set) out.add(name);
  return out;
}
function blockDeps(blocks) {
  if (!blocks || !blocks.length) return EMPTY_SET;
  for (let i = 0; i < blocks.length; i++) {
    const b = blocks[i];
    if (!b || !b.deps || b.deps === STAR_SET || b.deps.has('*')) return STAR_SET;
  }
  if (blocks.length === 1) return blocks[0].deps;
  const out = new Set();
  for (let i = 0; i < blocks.length; i++) {
    for (const name of blocks[i].deps) out.add(name);
  }
  return out;
}
function needsUpdate(deps, changes) {
  if (!changes || changes === STAR_SET || changes.has('*') || !deps || deps === STAR_SET || deps.has('*')) return true;
  for (const name of deps) if (changes.has(name)) return true;
  return false;
}

// Compiles `expr` into fn($v, $l) where $v holds view vars (props + stores + lets),
// $l holds lexical locals (List / Match / Route / Catch bindings), and `globals`
// holds runtime externs/contexts. Precedence: lexical local > view var > global.
export function compileExpr(expr, varNames = [], localNames = [], precompiled = null, globals = null, globalNames = EMPTY_ARRAY) {
  if (typeof precompiled === 'function') {
    const g = globals || EMPTY;
    return ($v, $l) => precompiled($v, $l, g);
  }
  const key = `${varNames.join(',')}|${localNames.join(',')}|${globalNames.join(',')}|${expr}`;
  let raw = exprCache.get(key);
  if (!raw) {
    // Destructure only names the expression mentions: keeps evaluation cheap
    // even with many stores/externs in scope.
    const words = new Set(expr.match(/[A-Za-z_$][\w$]*/g) || []);
    const locals = localNames.filter((n) => words.has(n));
    const vars = varNames.filter((n) => !localNames.includes(n) && words.has(n));
    const globs = globalNames.filter((n) => !localNames.includes(n) && !varNames.includes(n) && words.has(n));
    const dg = globs.length ? `const {${globs.join(',')}} = $g;` : '';
    const dv = vars.length ? `const {${vars.join(',')}} = $v;` : '';
    const dl = locals.length ? `const {${locals.join(',')}} = $l;` : '';
    try {
      raw = new Function('$v', '$l', '$g', `"use strict";${dg}${dv}${dl}return (${expr});`);
    } catch (err) {
      if (!compileErrors.has(expr)) {
        compileErrors.add(expr);
        console.error(`FOAR: cannot compile expression \`${expr}\`: ${err.message}`);
      }
      raw = () => undefined;
    }
    exprCache.set(key, raw);
  }
  if (!globals) return raw;
  return ($v, $l) => raw($v, $l, globals);
}

const HELPERS = ['__transition', '__emit', '__asyncTransition', '__spawn'];

// Compiles an effect body once. Returns { fn, names, externs } where fn takes
// the values for `names`, the helpers, then the `externs` (host functions),
// and returns the store values (in storeNames order) after the body ran.
function compileEffect(eff, storeNames, propNames, externNames, cache) {
  return compileEffectWithPrecompiled(eff, storeNames, propNames, externNames, cache, null);
}

function effectKey(eff, storeNames, propNames) {
  return `${storeNames.join(',')}|${propNames.join(',')}|${(eff.params || []).map((p) => p.name).join(',')}|${eff.jsBody}`;
}

function compileEffectWithPrecompiled(eff, storeNames, propNames, externNames, cache, precompiled) {
  const cacheKey = `${storeNames.join(',')}|${propNames.join(',')}`;
  let byScope = cache.get(eff);
  if (byScope && byScope.has(cacheKey)) return byScope.get(cacheKey);
  const paramNames = (eff.params || []).map((p) => p.name);
  const names = dedupe([...storeNames, ...propNames, ...paramNames]);
  const externs = externNames.filter((n) => !names.includes(n) && !HELPERS.includes(n));
  const staticFn = precompiled?.effects?.[effectKey(eff, storeNames, propNames)];
  let compiled;
  if (typeof staticFn === 'function') {
    compiled = { fn: null, staticFn, names, paramNames, externs };
  } else {
    const retStores = storeNames.join(',');
    const src = `"use strict";
const __spawn = (p, ok, err) => __spawnRaw(p, ok ? (v) => { ok(v); return [${retStores}]; } : null, err ? (e) => { err(e); return [${retStores}]; } : null);
(() => {
${eff.jsBody}
})();
return [${retStores}];`;
    let fn;
    try {
      fn = new Function(...names, '__transition', '__emit', '__asyncTransition', '__spawnRaw', ...externs, src);
    } catch (err) {
      console.error(`FOAR: cannot compile effect ${eff.name || 'on_exit'}: ${err.message}\n${eff.jsBody}`);
      fn = () => null;
    }
    compiled = { fn, names, paramNames, externs };
  }
  if (!byScope) {
    byScope = new Map();
    cache.set(eff, byScope);
  }
  byScope.set(cacheKey, compiled);
  return compiled;
}

// ---------------------------------------------------------------------------
// Runtime
// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------
// i18n: t(key, params) with {name} placeholders, plural objects picked by
// Intl.PluralRules (params.count), locale -> base language -> fallback lookup.
// ---------------------------------------------------------------------------
export function createI18n({ locale, fallback = 'en', messages = {} } = {}) {
  let current = locale || fallback;
  let plural = new Intl.PluralRules(current);
  let numbers = new Intl.NumberFormat(current);
  const missing = new Set();
  function lookup(key) {
    for (const tb of [messages[current], messages[current.split('-')[0]], messages[fallback]]) {
      if (tb && tb[key] !== undefined) return tb[key];
    }
    if (!missing.has(`${current}:${key}`) && Object.keys(messages).length) {
      missing.add(`${current}:${key}`);
      console.warn(`FOAR i18n: missing message "${key}" (${current})`);
    }
    return key;
  }
  function t(key, params) {
    let msg = lookup(key);
    if (msg && typeof msg === 'object') {
      const n = Number(params?.count ?? 0);
      msg = (n === 0 && msg.zero !== undefined ? msg.zero : msg[plural.select(n)]) ?? msg.other ?? key;
    }
    if (!params) return msg;
    return String(msg).replace(/\{(\w+)\}/g, (m, name) => {
      const v = params[name];
      if (v === undefined) return m;
      return typeof v === 'number' ? numbers.format(v) : String(v);
    });
  }
  return {
    t,
    get locale() { return current; },
    get dir() { return RTL.has(current.split('-')[0]) ? 'rtl' : 'ltr'; },
    get locales() { return Object.keys(messages); },
    setLocale(next) {
      current = next;
      plural = new Intl.PluralRules(current);
      numbers = new Intl.NumberFormat(current);
    },
  };
}

// ---------------------------------------------------------------------------
// Router utilities (shared by client runtime, hydration, and zero-DOM SSR)
// ---------------------------------------------------------------------------
function normalizePath(p) {
  if (!p) return '/';
  let s = String(p);
  if (!s.startsWith('/')) s = '/' + s;
  if (s.length > 1 && s.endsWith('/')) s = s.slice(0, -1);
  return s;
}

export function parseUrl(raw = '/') {
  const str = String(raw || '/');
  const hashIdx = str.indexOf('#');
  const hash = hashIdx >= 0 ? str.slice(hashIdx + 1) : '';
  const beforeHash = hashIdx >= 0 ? str.slice(0, hashIdx) : str;
  const qIdx = beforeHash.indexOf('?');
  const path = normalizePath(qIdx >= 0 ? beforeHash.slice(0, qIdx) : beforeHash);
  const query = {};
  if (qIdx >= 0) {
    const qs = beforeHash.slice(qIdx + 1);
    for (const part of qs.split('&')) {
      if (!part) continue;
      const eq = part.indexOf('=');
      const k = decodeURIComponent(eq >= 0 ? part.slice(0, eq) : part);
      const v = decodeURIComponent(eq >= 0 ? part.slice(eq + 1) : '');
      query[k] = v;
    }
  }
  return { path, query, hash };
}

export function matchRoute(pattern, pathname) {
  const pat = String(pattern || '').trim();
  const path = normalizePath(pathname);
  if (pat === '*' || pat === '/*') return {};
  const pSegs = normalizePath(pat).split('/').filter(Boolean);
  const uSegs = path.split('/').filter(Boolean);
  const params = {};
  for (let i = 0; i < pSegs.length; i++) {
    const ps = pSegs[i];
    if (ps.startsWith('*')) {
      const key = ps.slice(1) || 'rest';
      params[key] = uSegs.slice(i).map(decodeURIComponent).join('/');
      return params;
    }
    if (i >= uSegs.length) return null;
    if (ps.startsWith(':')) {
      params[ps.slice(1)] = decodeURIComponent(uSegs[i]);
    } else if (ps !== uSegs[i]) {
      return null;
    }
  }
  return pSegs.length === uSegs.length ? params : null;
}

function escapeHtml(s) {
  return String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
}

// ---- untrusted HTML and URLs ------------------------------------------------------------
// Data can come from anyone (other users, an API). Link/Image/Video URLs and
// RichText HTML go through these on the client and in SSR alike.

const ENTITY = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', colon: ':', tab: '\t', newline: '\n', sol: '/', lpar: '(', rpar: ')', period: '.', comma: ',', semi: ';', equals: '=', excl: '!', num: '#', percnt: '%', plus: '+', dollar: '$' };
/** Decodes character references the way the browser will (numeric and common named). */
function decodeEntities(s) {
  return String(s).replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);?/gi, (m, e) => {
    if (e[0] === '#') {
      const code = e[1] === 'x' || e[1] === 'X' ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
      return code > 0 && code < 0x110000 ? String.fromCodePoint(code) : '�';
    }
    const v = ENTITY[e.toLowerCase()];
    return v !== undefined ? v : m;
  });
}

const URL_SCHEME = /^([a-z][a-z0-9+.-]*):/i;
const DATA_MEDIA = /^data:(image\/(png|gif|jpe?g|webp|avif|bmp|svg\+xml)|video\/(mp4|webm|ogg)|audio\/(mpeg|ogg|wav|webm))[;,]/i;
/**
 * A URL that can't run script: http(s), mailto, tel, relative URLs, and (for
 * media) data: images, video and audio. Anything else (javascript:, vbscript:,
 * data:text/html, …) becomes '' and the attribute is left out.
 */
export function safeUrl(value, media = false) {
  if (value === undefined || value === null || value === false) return '';
  const raw = String(value);
  // the browser ignores these when it parses a URL's scheme
  const s = decodeEntities(raw).replace(/[\u0000- \u007f-\u009f]/g, '');
  const scheme = URL_SCHEME.exec(s)?.[1].toLowerCase();
  if (!scheme) return raw.trim();
  if (scheme === 'http' || scheme === 'https' || scheme === 'mailto' || scheme === 'tel') return raw.trim();
  if (media && scheme === 'data' && DATA_MEDIA.test(s)) return raw.trim();
  if (media && scheme === 'blob') return raw.trim();
  return '';
}

const RICH_TAGS = new Set('a abbr b bdi bdo blockquote br caption cite code col colgroup dd del details dfn div dl dt em figcaption figure font h1 h2 h3 h4 h5 h6 hr i img ins kbd li mark ol p pre q rp rt ruby s samp small span strike strong sub summary sup table tbody td tfoot th thead time tr u ul var wbr'.split(' '));
const VOID_TAGS = new Set(['br', 'hr', 'img', 'wbr', 'col']);
// dropped together with everything inside them
const DROP_WITH_CONTENT = new Set('script style iframe frame frameset object embed applet noscript noembed noframes template textarea title xmp plaintext math svg select option button form input base link meta head'.split(' '));
const RICH_ATTRS = new Set('class style title lang dir align color face size colspan rowspan scope headers alt width height start reversed type datetime open contenteditable spellcheck href src target rel cite'.split(' '));
const DANGEROUS_CSS = /expression\s*\(|javascript:|vbscript:|url\s*\(|@import|behavior\s*:|-moz-binding/i;

/**
 * RichText's HTML, rebuilt from an allowlist: text formatting, lists, tables,
 * links and images survive; scripts, event handlers, javascript: URLs, forms,
 * frames and styles that load resources don't. Every tag and attribute in the
 * result was emitted by this function, with escaped values.
 */
export function sanitizeHtml(html) {
  const src = String(html ?? '');
  const out = [];
  const open = [];
  const TAG = /<!--[\s\S]*?(?:-->|$)|<![^>]*>?|<\?[^>]*>?|<(\/?)([a-zA-Z][a-zA-Z0-9:-]*)((?:[^>"']|"[^"]*"|'[^']*')*)>/g;
  const ATTR = /([^\s"'>/=]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g;
  let last = 0;
  let skip = null; // the element whose content is being dropped
  const text = (t) => { if (!skip && t) out.push(t.replace(/</g, '&lt;').replace(/>/g, '&gt;')); };
  for (let m; (m = TAG.exec(src)); ) {
    text(src.slice(last, m.index));
    last = TAG.lastIndex;
    if (!m[2]) continue; // comment, doctype, processing instruction
    const closing = m[1] === '/';
    const tag = m[2].toLowerCase();
    if (skip) {
      if (closing && tag === skip) skip = null;
      continue;
    }
    if (DROP_WITH_CONTENT.has(tag)) {
      if (!closing && !/\/\s*$/.test(m[3])) skip = tag;
      continue;
    }
    if (!RICH_TAGS.has(tag)) continue; // unknown tags go, their text stays
    if (closing) {
      const at = open.lastIndexOf(tag);
      if (at === -1) continue; // nothing to close: never close the container around RichText
      while (open.length > at) out.push(`</${open.pop()}>`);
      continue;
    }
    let attrs = '';
    let blank = false;
    for (let a; (a = ATTR.exec(m[3])); ) {
      const name = a[1].toLowerCase();
      if (!(RICH_ATTRS.has(name) || /^data-[a-z0-9_.-]+$/.test(name) || /^aria-[a-z]+$/.test(name))) continue;
      let value = decodeEntities(a[2] ?? a[3] ?? a[4] ?? '');
      if (name === 'href' || name === 'src' || name === 'cite') {
        value = safeUrl(value, name === 'src');
        if (!value) continue;
      } else if (name === 'style') {
        if (DANGEROUS_CSS.test(value)) continue;
      } else if (name === 'target') {
        if (value !== '_blank' && value !== '_self') continue;
        blank = value === '_blank';
      } else if (name === 'contenteditable') {
        if (value !== 'false' && value !== 'true') continue;
      } else if (name === 'rel') continue; // set below for target=_blank
      attrs += ` ${name}="${escapeHtml(value)}"`;
    }
    if (tag === 'a' && blank) attrs += ' rel="noopener noreferrer"';
    out.push(`<${tag}${attrs}>`);
    if (!VOID_TAGS.has(tag)) open.push(tag);
  }
  text(src.slice(last));
  while (open.length) out.push(`</${open.pop()}>`);
  return out.join('');
}

function inlineStyleToCss(key, val) {
  if (val === undefined || val === null || val === false || val === '') return '';
  if (key === 'layout') return `display:flex;flex-direction:${val === 'horizontal' ? 'row' : 'column'}`;
  if (key === 'align') return `align-items:${val}`;
  return `${key}:${val}`;
}

function buildFunctions(ast, env) {
  const fns = ast.functions || [];
  if (!fns.length) return {};
  const out = {};
  const statics = ast.__foarCompiled?.functions || EMPTY;
  const allNames = dedupe([...Object.keys(env), ...fns.map((f) => f.name)]).filter((n) => /^[A-Za-z_$][\w$]*$/.test(n));
  for (const f of fns) {
    const pNames = (f.params || []).map((p) => p.name);
    const staticFn = statics[f.name];
    if (typeof staticFn === 'function') {
      out[f.name] = (...args) => staticFn(args, env, out);
      continue;
    }
    const extNames = allNames.filter((n) => !pNames.includes(n));
    let raw;
    try {
      raw = new Function(...pNames, ...extNames, `"use strict";\n${f.jsBody}`);
    } catch (err) {
      console.error(`FOAR: cannot compile fn ${f.name}: ${err.message}`);
      raw = () => undefined;
    }
    out[f.name] = (...args) => {
      const vals = pNames.map((_, i) => args[i]);
      for (const n of extNames) vals.push(out[n] !== undefined ? out[n] : env[n]);
      return raw.apply(null, vals);
    };
  }
  return out;
}

function isEditableTarget(el) {
  if (!el || el.nodeType !== 1) return false;
  const tag = el.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || el.isContentEditable;
}

function comboAllowsInInput(combo) {
  const s = String(combo || '').toLowerCase();
  return (
    s.includes('mod+') || s.includes('ctrl+') || s.includes('control+') ||
    s.includes('meta+') || s.includes('cmd+') || s.includes('alt+') || s.includes('option+') ||
    s === 'escape' || s === 'esc'
  );
}

const MOTION_PRESETS = Object.freeze({
  fade: [{ opacity: 0 }, { opacity: 1 }],
  'fade-up': [{ opacity: 0, transform: 'translateY(6px)' }, { opacity: 1, transform: 'translateY(0)' }],
  'fade-down': [{ opacity: 0, transform: 'translateY(-6px)' }, { opacity: 1, transform: 'translateY(0)' }],
  scale: [{ opacity: 0, transform: 'scale(0.96)' }, { opacity: 1, transform: 'scale(1)' }],
  'slide-left': [{ opacity: 0, transform: 'translateX(12px)' }, { opacity: 1, transform: 'translateX(0)' }],
  'slide-right': [{ opacity: 0, transform: 'translateX(-12px)' }, { opacity: 1, transform: 'translateX(0)' }],
});

const EASING_ALIASES = Object.freeze({
  spring: 'cubic-bezier(0.22, 1, 0.36, 1)',
  snappy: 'cubic-bezier(0.16, 1, 0.3, 1)',
});

const COMPOSITE_ROLES = Object.freeze({
  tab: { container: '[role="tablist"]', item: '[role="tab"]', axis: 'x' },
  radio: { container: '[role="radiogroup"]', item: '[role="radio"]', axis: 'both' },
  menuitem: { container: '[role="menu"],[role="menubar"]', item: '[role="menuitem"],[role="menuitemcheckbox"],[role="menuitemradio"]', axis: 'y' },
  menuitemcheckbox: { container: '[role="menu"],[role="menubar"]', item: '[role="menuitem"],[role="menuitemcheckbox"],[role="menuitemradio"]', axis: 'y' },
  menuitemradio: { container: '[role="menu"],[role="menubar"]', item: '[role="menuitem"],[role="menuitemcheckbox"],[role="menuitemradio"]', axis: 'y' },
  option: { container: '[role="listbox"]', item: '[role="option"]', axis: 'y' },
});

function handleAriaArrows(e) {
  const k = e.key;
  if (k !== 'ArrowRight' && k !== 'ArrowLeft' && k !== 'ArrowDown' && k !== 'ArrowUp' && k !== 'Home' && k !== 'End') return;
  const target = e.target;
  if (!target || typeof target.getAttribute !== 'function') return;
  const role = target.getAttribute('role');
  const spec = role && COMPOSITE_ROLES[role];
  if (!spec) return;
  const group = target.closest(spec.container);
  if (!group) return;
  const orient = group.getAttribute('aria-orientation');
  const isMenubar = group.getAttribute('role') === 'menubar';
  const axis = orient === 'vertical' ? 'y' : orient === 'horizontal' ? 'x' : isMenubar ? 'x' : spec.axis;
  let dir = 0;
  if (k === 'Home') dir = -2;
  else if (k === 'End') dir = 2;
  else if (axis === 'x' && (k === 'ArrowRight' || k === 'ArrowLeft')) dir = k === 'ArrowRight' ? 1 : -1;
  else if (axis === 'y' && (k === 'ArrowDown' || k === 'ArrowUp')) dir = k === 'ArrowDown' ? 1 : -1;
  else if (axis === 'both') dir = (k === 'ArrowRight' || k === 'ArrowDown') ? 1 : -1;
  else return;
  const items = [...group.querySelectorAll(spec.item)].filter(
    (el) => !el.disabled && el.getAttribute('aria-disabled') !== 'true' && !el.hidden,
  );
  const idx = items.indexOf(target);
  if (idx < 0 || items.length < 2) return;
  const nextIdx = dir === -2 ? 0 : dir === 2 ? items.length - 1 : (idx + dir + items.length) % items.length;
  const next = items[nextIdx];
  if (!next) return;
  e.preventDefault();
  if (next.tabIndex < 0 && !next.hasAttribute('tabindex')) next.tabIndex = 0;
  next.focus();
  next.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
}

function clampHeadingLevel(v) {
  const n = Number(v);
  return Number.isFinite(n) ? Math.min(6, Math.max(1, Math.round(n))) : 2;
}

function headingMeta(node) {
  const na = node.namedArgs || EMPTY;
  if (na.level !== undefined) return { levelExpr: na.level, textExpr: node.args[0] };
  if (node.args.length >= 2) return { levelExpr: node.args[0], textExpr: node.args[1] };
  return { levelExpr: null, textExpr: node.args[0] };
}

function matchesKeyCombo(e, combo) {
  const parts = String(combo || '').split('+').map((p) => p.trim().toLowerCase()).filter(Boolean);
  if (!parts.length) return false;
  const key = parts[parts.length - 1];
  const mods = new Set(parts.slice(0, -1));
  const wantMod = mods.has('mod');
  const wantCtrl = mods.has('ctrl') || mods.has('control');
  const wantMeta = mods.has('meta') || mods.has('cmd');
  const wantAlt = mods.has('alt') || mods.has('option');
  const wantShift = mods.has('shift');
  if (wantMod) {
    if (!(e.metaKey || e.ctrlKey)) return false;
  } else {
    if (Boolean(e.ctrlKey) !== wantCtrl) return false;
    if (Boolean(e.metaKey) !== wantMeta) return false;
  }
  if (Boolean(e.altKey) !== wantAlt) return false;
  if (Boolean(e.shiftKey) !== wantShift) return false;
  const evKey = (e.key || '').toLowerCase();
  return evKey === key || (key === 'esc' && evKey === 'escape') || (key === 'space' && evKey === ' ');
}

/**
 * Contexts in dependency order: one whose stores or lets read `Other.x` comes
 * after Other, so its initial values see Other's. Cycles keep source order.
 */
function contextsInOrder(list = []) {
  const byName = new Map(list.map((c) => [c.name, c]));
  const reads = (c) => {
    const text = [...c.stores.map((s) => s.initExpr), ...(c.derived || []).map((d) => d.expr)].join('\n');
    return list.filter((o) => o !== c && new RegExp(`\\b${o.name}\\.`).test(text)).map((o) => o.name);
  };
  const out = [];
  const state = new Map();
  const visit = (c) => {
    if (state.get(c.name)) return;
    state.set(c.name, 'visiting');
    for (const dep of reads(c)) if (!state.get(dep)) visit(byName.get(dep));
    out.push(c);
  };
  for (const c of list) visit(c);
  return out;
}

export function createFoarRuntime(ast, container, callbacks = {}) {
  normalizeCompactAst(ast);
  const rootViewDecl = ast.views[0];
  if (!rootViewDecl) {
    container.textContent = 'No view declarations found in .foar file.';
    return null;
  }

  const rid = ++runtimeCounter;
  const staticProgram = ast.__foarCompiled || EMPTY;
  const legacyWrappers = ast.wrappers || EMPTY;
  let inRestrictedParent = false;
  const doc = container.ownerDocument;
  const win = doc.defaultView || (typeof window !== 'undefined' ? window : null);
  const viewMap = new Map(ast.views.map((v) => [v.name, v]));
  const instances = new Map(); // key -> instance (live registry)
  const HANDLERS = Symbol('f4-handlers'); // element[HANDLERS] -> { [eventType]: fn } (proxy-safe & GC-safe)
  const CAPTURE = Symbol('f4-capture'); // element[CAPTURE] -> capture-phase handlers (`on_click_capture`)
  const HANDLED = Symbol('f4-handled'); // guards against nested Portal / container double-dispatch
  const refs = new Map(); // #ref_name / ref: -> live DOM element
  const runtimeCleanups = [];
  // DOM event types some element listens for: a delegated listener each, on the root and on portals
  const usedEventTypes = new Set(EVENT_TYPES);
  const listeningRoots = new Set();
  const FOAR_DRAG = new Set(['on_drag_start', 'on_drag_end', 'on_drop']);
  const listenerOptions = (type) => ({ capture: NON_BUBBLING.has(type), passive: PASSIVE.has(type) });
  /** A new event type in use: listen for it on every root (the mount element, portals). */
  function useType(type) {
    if (usedEventTypes.has(type)) return;
    usedEventTypes.add(type);
    for (const root of listeningRoots) root.addEventListener(type, dispatch, listenerOptions(type));
  }
  function listen(root) {
    listeningRoots.add(root);
    for (const type of usedEventTypes) root.addEventListener(type, dispatch, listenerOptions(type));
    for (const type of DRAG_TYPES) root.addEventListener(type, onDrag);
  }
  function unlisten(root) {
    listeningRoots.delete(root);
    for (const type of usedEventTypes) root.removeEventListener(type, dispatch, listenerOptions(type));
    for (const type of DRAG_TYPES) root.removeEventListener(type, onDrag);
  }

  // `-> on_resize(Effect)`: one ResizeObserver for the app. Its callback runs after
  // layout and before paint, and FOAR applies updates in a microtask, so the
  // first frame after a resize already shows the new state (no transient overflow).
  let resizeObserver = null;
  const resizeHandlers = new WeakMap();
  function observeResize(el, fn) {
    if (typeof ResizeObserver === 'undefined') return;
    resizeObserver = resizeObserver || new ResizeObserver((entries) => {
      for (const entry of entries) {
        const t = entry.target;
        if (!t.isConnected) {
          resizeObserver.unobserve(t);
          continue;
        }
        const box = entry.borderBoxSize?.[0];
        resizeHandlers.get(t)?.({
          width: box ? box.inlineSize : entry.contentRect.width,
          height: box ? box.blockSize : entry.contentRect.height,
          content_width: entry.contentRect.width,
          content_height: entry.contentRect.height,
        });
      }
    });
    resizeHandlers.set(el, fn);
    resizeObserver.observe(el);
  }
  const hosts = new Map(); // Host(name:) -> DOM node for imperative integrations
  const dragSources = new WeakMap(); // element -> () => { payload, text }
  const dropTargets = new WeakMap(); // element -> () => (payload) => void
  let dragging = null; // { payload, el }
  let dropOver = null; // element showing f4-drop-over
  const pendingGlobalChanges = new Set();
  const pendingHostMounts = [];
  let deferHostMounts = true;
  let emitDepth = 0;
  const subViewPropCache = new WeakMap();
  const nodeOwnDepsCache = new WeakMap();
  const nodePlanCache = new WeakMap();

  function flushHostMounts() {
    if (deferHostMounts || !pendingHostMounts.length) return;
    const queue = pendingHostMounts.splice(0, pendingHostMounts.length);
    for (let i = 0; i < queue.length; i++) queue[i]();
  }

  function setHost(name, el, info) {
    if (!name) return;
    const key = String(name);
    const prior = hosts.get(key);
    if (prior === el) return;
    if (prior && prior !== el) callbacks.onUnmount?.(prior, { ...info, name: key, replaced: true });
    hosts.set(key, el);
    el.dataset.f4Host = key;
    if (deferHostMounts || (!el.isConnected && !container.contains(el))) {
      pendingHostMounts.push(() => {
        if (!destroyed && hosts.get(key) === el) {
          callbacks.onMount?.(el, { ...info, name: key });
        }
      });
    } else {
      callbacks.onMount?.(el, { ...info, name: key });
    }
  }

  function clearHost(name, el, info) {
    if (!name) return;
    const key = String(name);
    if (hosts.get(key) !== el) return;
    hosts.delete(key);
    delete el.dataset.f4Host;
    callbacks.onUnmount?.(el, { ...info, name: key });
  }

  // ---- hydration state & cursor --------------------------------------------
  let hydrating = callbacks.hydrate === true;
  let initialState = callbacks.initialState || null;
  if (hydrating && !initialState) {
    const stateEl = doc.getElementById('__foar_state__');
    if (stateEl?.textContent) {
      try {
        initialState = JSON.parse(stateEl.textContent);
      } catch {}
    }
  }
  const initialInstances = initialState?.instances || initialState || null;
  const hyStack = [];
  let hyCursor = hydrating ? container.firstElementChild : null;

  function claim(tag, namespace = null) {
    if (hydrating && hyCursor && hyCursor.tagName && hyCursor.tagName.toLowerCase() === tag) {
      const el = hyCursor;
      hyCursor = el.nextElementSibling;
      return { el, claimed: true };
    }
    return { el: namespace ? doc.createElementNS(namespace, tag) : doc.createElement(tag), claimed: false };
  }
  function enterHydrate(parentEl, claimed) {
    if (!hydrating) return;
    hyStack.push(hyCursor);
    hyCursor = claimed ? parentEl.firstElementChild : null;
  }
  function leaveHydrate() {
    if (!hydrating) return;
    hyCursor = hyStack.pop() ?? null;
  }

  // ---- router --------------------------------------------------------------
  const routerCfg = callbacks.router || {};
  const routerMode =
    routerCfg.mode ||
    (callbacks.url !== undefined || routerCfg.initialPath !== undefined
      ? 'memory'
      : win && win.history && typeof win.location?.pathname === 'string' && !win.location.pathname.includes('/playground')
        ? 'history'
        : 'memory');

  function readBrowserUrl() {
    if (callbacks.url !== undefined) return callbacks.url;
    if (routerCfg.initialPath !== undefined) return routerCfg.initialPath;
    if (initialState?.route) return initialState.route;
    if (!win || !win.location) return '/';
    if (routerMode === 'hash') return (win.location.hash || '#/').replace(/^#/, '') || '/';
    if (routerMode === 'history') return `${win.location.pathname || '/'}${win.location.search || ''}${win.location.hash || ''}`;
    return '/';
  }

  const initialParsed = parseUrl(readBrowserUrl());
  const route = {
    path: initialParsed.path,
    query: initialParsed.query,
    hash: initialParsed.hash,
    params: {},
  };

  function applyRoute(nextUrl, mode = 'push') {
    const parsed = parseUrl(nextUrl);
    const full = `${parsed.path}${Object.keys(parsed.query).length ? '?' + new URLSearchParams(parsed.query).toString() : ''}${parsed.hash ? '#' + parsed.hash : ''}`;
    route.path = parsed.path;
    route.query = parsed.query;
    route.hash = parsed.hash;
    route.params = {};
    pendingGlobalChanges.add('route');
    if (win && routerMode === 'history' && win.history) {
      try {
        if (mode === 'replace') win.history.replaceState(null, '', full);
        else if (mode === 'push') win.history.pushState(null, '', full);
      } catch {}
    } else if (win && routerMode === 'hash' && win.location) {
      if (mode === 'replace') win.location.replace(`#${full}`);
      else if (mode === 'push') win.location.hash = `#${full}`;
    }
    callbacks.onNavigate?.({ ...route, url: full });
    invalidate();
  }

  const navigate = (to) => applyRoute(to, 'push');
  const replace = (to) => applyRoute(to, 'replace');
  const onPopState = () => {
    if (destroyed) return;
    const cur = routerMode === 'hash'
      ? (win.location.hash || '#/').replace(/^#/, '') || '/'
      : `${win.location.pathname || '/'}${win.location.search || ''}${win.location.hash || ''}`;
    applyRoute(cur, 'pop');
  };
  if (win && (routerMode === 'history' || routerMode === 'hash')) {
    win.addEventListener(routerMode === 'hash' ? 'hashchange' : 'popstate', onPopState);
  }

  // Attribute helper: null/undefined/false-for-non-aria removes, booleans become "true"/"false".
  function removeAttr(el, name) {
    if (name) el.removeAttribute(name);
  }
  function warnUnsafeUrl(v) {
    const key = `url:${String(v).slice(0, 40)}`;
    if (warned.has(key)) return;
    warned.add(key);
    console.warn(`FOAR: blocked an unsafe URL (${String(v).slice(0, 40)}…): only http(s), mailto, tel, relative and media data: URLs are allowed`);
  }
  function setAttr(el, name, v) {
    if (!name) return;
    if (v === undefined || v === null || v === '') el.removeAttribute(name);
    else el.setAttribute(name, typeof v === 'boolean' ? String(v) : v);
  }
  // For `data:` and `data_*`: empty string `""` is a valid HTML presence attribute (only null/undefined/false remove).
  function setDataAttr(el, name, v) {
    if (!name) return;
    if (v === undefined || v === null || v === false) el.removeAttribute(name);
    else el.setAttribute(name, v === true ? 'true' : String(v));
  }
  const asyncTimers = new Set();
  const warned = new Set();
  const badges = callbacks.badges === true;
  // Host functions callable from .foar expressions and effects
  // (`persist(notes);`, `Text(fmt_date(note.updated))`).
  // ---- i18n ------------------------------------------------------------------
  // `callbacks.i18n` is a config ({ locale, fallback, messages }) or a shared
  // translator from createI18n() that host code also uses.
  const i18n = callbacks.i18n && typeof callbacks.i18n.t === 'function' ? callbacks.i18n : createI18n(callbacks.i18n || {});
  const t = i18n.t;
  function applyLocale() {
    container.lang = i18n.locale;
    container.dir = i18n.dir;
  }

  // t_key("a.b") marks a key that is stored now and translated later (gettext's N_()).
  const t_key = (key) => key;
  // announce("Saved"): a polite live region (`announce("Error", "assertive")` interrupts).
  // WCAG 4.1.3 status messages, without building your own region.
  const liveRegions = {};
  function announce(message, politeness = 'polite') {
    if (!doc.body) return;
    const kind = politeness === 'assertive' ? 'assertive' : 'polite';
    let region = liveRegions[kind];
    if (!region) {
      region = liveRegions[kind] = doc.createElement('div');
      region.className = 'f4-sr-only';
      region.setAttribute('role', kind === 'assertive' ? 'alert' : 'status');
      region.setAttribute('aria-live', kind);
      region.setAttribute('aria-atomic', 'true');
      doc.body.appendChild(region);
    }
    // empty, then fill on the next tick: the same message twice is announced twice
    region.textContent = '';
    setTimeout(() => {
      region.textContent = String(message ?? '');
    }, 30);
  }
  // focus("#main") / focus("search-input"): move keyboard focus to an element
  // by id, Host(name:), or CSS selector. Adds tabindex="-1" if needed so
  // landmarks like <main> can receive programmatic focus (WCAG 2.4.1 / 2.4.3).
  function focus(target) {
    if (!target) return false;
    const s = String(target).trim();
    if (!s) return false;
    let el = null;
    if (s.startsWith('#')) {
      el = refs.get(s.slice(1)) || null;
      if (!el) { try { el = doc.querySelector(s); } catch {} }
    } else if (s.startsWith('.') || s.startsWith('[')) {
      try { el = doc.querySelector(s); } catch {}
    } else {
      el = refs.get(s) || doc.getElementById(s) || hosts.get(s) || null;
    }
    if (!el || typeof el.focus !== 'function') return false;
    if (el.tabIndex < 0 && !el.hasAttribute('tabindex')) el.setAttribute('tabindex', '-1');
    el.focus();
    return true;
  }
  function motionDisabled() {
    if (callbacks.reducedMotion === false) return false;
    return Boolean(win?.matchMedia?.('(prefers-reduced-motion: reduce)')?.matches);
  }
  function normalizeMotion(spec, isExit = false) {
    if (!spec || spec === 'none' || spec === false) return null;
    const obj = typeof spec === 'string' ? { preset: spec } : spec;
    const preset = MOTION_PRESETS[obj.preset || obj.name];
    const frames = Array.isArray(obj.keyframes)
      ? obj.keyframes
      : (obj.from && obj.to)
        ? [obj.from, obj.to]
        : preset
          ? (isExit ? [preset[1], preset[0]] : preset)
          : null;
    if (!frames) return null;
    const rawEase = obj.easing || (isExit ? 'ease-in' : 'cubic-bezier(0.16, 1, 0.3, 1)');
    return {
      frames,
      duration: Number.isFinite(Number(obj.duration)) ? Number(obj.duration) : (isExit ? 120 : 180),
      easing: EASING_ALIASES[rawEase] || rawEase,
    };
  }
  function runEnterMotion(el, spec) {
    if (!el || typeof el.animate !== 'function' || motionDisabled()) return;
    const m = normalizeMotion(spec, false);
    if (!m) return;
    try { el.animate(m.frames, { duration: m.duration, easing: m.easing, fill: 'backwards' }); } catch {}
  }
  function runExitMotion(el, spec) {
    if (!el || !el.isConnected || typeof el.animate !== 'function' || motionDisabled() || !doc.body) return;
    const m = normalizeMotion(spec, true);
    if (!m) return;
    const r = el.getBoundingClientRect?.();
    if (!r || (r.width === 0 && r.height === 0)) return;
    try {
      const ghost = el.cloneNode(true);
      ghost.setAttribute('aria-hidden', 'true');
      ghost.style.position = 'fixed';
      ghost.style.left = `${r.left}px`;
      ghost.style.top = `${r.top}px`;
      ghost.style.width = `${r.width}px`;
      ghost.style.height = `${r.height}px`;
      ghost.style.margin = '0';
      ghost.style.pointerEvents = 'none';
      ghost.style.zIndex = '9999';
      doc.body.appendChild(ghost);
      const anim = ghost.animate(m.frames, { duration: m.duration, easing: m.easing, fill: 'forwards' });
      anim.onfinish = () => ghost.remove();
      anim.oncancel = () => ghost.remove();
    } catch {}
  }
  function matchStateAnim(anims, from, to) {
    if (!anims || !anims.length) return null;
    return (
      anims.find((a) => a.from === from && a.to === to) ||
      anims.find((a) => a.from === from && a.to === '*') ||
      anims.find((a) => a.from === '*' && a.to === to) ||
      anims.find((a) => a.from === '*' && a.to === '*') ||
      null
    );
  }
  const externs = Object.assign(
    Object.create(null),
    { random_uuid, t, t_key, route, navigate, replace, announce, focus, __f4Contains, __f4IsEmpty, __f4Clone },
    callbacks.bindings || {},
  );
  let externNames = EMPTY_ARRAY;
  // Generated ES modules attach static evaluators. JSON programs deliberately
  // retain the legacy fallback below for playgrounds and tooling, but a module
  // built with `--format js` never reaches `new Function`.
  const compile = (expr, varNames, localNames = EMPTY_ARRAY) =>
    compileExpr(expr, varNames, localNames, staticProgram.expressions?.[expr], externs, externNames);
  const programFns = buildFunctions(ast, externs);
  Object.assign(externs, programFns);

  // ---- shared reactive contexts (`context Name { store ...; let ...; effect ... }`) ----
  const contexts = new Map();
  const initialContexts = initialState?.contexts || null;
  for (const ctxDecl of contextsInOrder(ast.contexts)) {
    const storeNames = ctxDecl.stores.map((s) => s.name);
    const derivedNames = (ctxDecl.derived || []).map((d) => d.name);
    const varNames = dedupe([...storeNames, ...derivedNames]);
    const ctxObj = {};
    const ctxRec = { decl: ctxDecl, storeNames, derivedNames, varNames, derived: [], obj: ctxObj };
    contexts.set(ctxDecl.name, ctxRec);
    externs[ctxDecl.name] = ctxObj;
  }
  externNames = Object.keys(externs).filter((n) => /^[A-Za-z_$][\w$]*$/.test(n));
  // Host functions the program didn't declare with `extern fn` may return
  // something new for the same arguments (a clock, host state): a view that
  // calls one in its render or lets re-evaluates everything on every update.
  // Declared externs are taken to be pure and keep the fine-grained updates.
  const declaredExterns = new Set((ast.externs || []).map((e) => e.name));
  const impureHostFns = new Set(Object.keys(callbacks.bindings || {}).filter((n) => !declaredExterns.has(n) && !Object.prototype.hasOwnProperty.call(programFns, n)));
  const effectCache = new Map();
  let destroyed = false;
  let scheduled = false;
  let catchDepth = 0;

  function recomputeContext(ctx) {
    for (const d of ctx.derived) {
      ctx.obj[d.name] = safeEval(d.fn, ctx.obj, EMPTY_LOCALS, d.expr);
    }
  }
  function recomputeAllContexts() {
    for (const ctx of contexts.values()) recomputeContext(ctx);
  }
  function runCtxEffect(ctx, ef, args = []) {
    recomputeAllContexts();
    const ctxNoop = () => {};
    const compiled = compileEffectWithPrecompiled(ef, ctx.storeNames, ctx.derivedNames, externNames, effectCache, staticProgram);
    const vals = [];
    for (let i = 0; i < compiled.names.length; i++) {
      const n = compiled.names[i];
      const pi = compiled.paramNames.indexOf(n);
      vals.push(pi !== -1 ? args[pi] : ctx.obj[n]);
    }
    const ctxSpawn = (work, onOk, onErr) => {
      Promise.resolve()
        .then(() => (typeof work === 'function' ? work() : work))
        .then(
          (val) => {
            if (destroyed) return;
            const out = onOk ? onOk(val) : null;
            if (out) for (let i = 0; i < ctx.storeNames.length; i++) ctx.obj[ctx.storeNames[i]] = out[i];
            recomputeAllContexts();
            invalidate();
          },
          (err) => {
            if (destroyed) return;
            const out = onErr ? onErr(err?.message || String(err)) : null;
            if (out) for (let i = 0; i < ctx.storeNames.length; i++) ctx.obj[ctx.storeNames[i]] = out[i];
            recomputeAllContexts();
            invalidate();
          },
        );
    };
    const ctxTransition = (next) => {
      if (typeof next === 'string' && next.includes('.')) {
        const [rName, rState] = next.split('.');
        const reg = ctx.regions?.get(rName);
        if (reg) {
          reg.state = rState;
          ctx.obj[rName].state = rState;
          invalidate();
        }
      }
    };
    vals.push(ctxTransition, ctxNoop, ctxNoop, ctxSpawn);
    for (const n of compiled.externs) vals.push(externs[n]);
    try {
      const out = compiled.staticFn
        ? compiled.staticFn(ctx.obj, args, [ctxTransition, ctxNoop, ctxNoop, ctxSpawn], externs)
        : compiled.fn.apply(null, vals);
      if (out) for (let i = 0; i < ctx.storeNames.length; i++) ctx.obj[ctx.storeNames[i]] = out[i];
      recomputeAllContexts();
    } catch (err) {
      console.error(`FOAR: error in context effect ${ctx.decl.name}.${ef.name || 'sub'}:`, err);
    }
    invalidate();
  }
  function attachSubscription(sub, evalSource, onTrigger, cleanups) {
    if (sub.kind === 'interval') {
      const ms = Math.max(1, Number(evalSource(sub.sourceExpr)) || 1000);
      const id = setInterval(() => onTrigger([]), ms);
      cleanups.push(() => clearInterval(id));
    } else if (sub.kind === 'stream') {
      const src = evalSource(sub.sourceExpr);
      const onMsg = (msg) => onTrigger([msg]);
      let unsub = null;
      if (typeof src === 'string' && typeof callbacks.bindings?.[src] === 'function') {
        unsub = callbacks.bindings[src](onMsg);
      } else if (src && typeof src.subscribe === 'function') {
        const handle = src.subscribe(onMsg);
        unsub = typeof handle === 'function' ? handle : () => handle?.unsubscribe?.();
      } else if (typeof src === 'function') {
        unsub = src(onMsg);
      } else if (src && typeof src.addEventListener === 'function') {
        src.addEventListener('message', onMsg);
        unsub = () => src.removeEventListener('message', onMsg);
      }
      if (typeof unsub === 'function') cleanups.push(unsub);
    }
  }
  for (const ctx of contexts.values()) {
    const savedCtx = hydrating && initialContexts && initialContexts[ctx.decl.name];
    for (const st of ctx.decl.stores) {
      if (savedCtx && Object.prototype.hasOwnProperty.call(savedCtx, st.name)) {
        ctx.obj[st.name] = savedCtx[st.name];
      } else {
        const fn = compile(st.initExpr, ctx.varNames, EMPTY_ARRAY);
        ctx.obj[st.name] = safeEval(fn, ctx.obj, EMPTY_LOCALS, st.initExpr);
      }
    }
    ctx.regions = new Map();
    for (const reg of ctx.decl.regions || EMPTY_ARRAY) {
      const rState = { decl: reg, state: reg.initialState || reg.states[0]?.name || 'Initial' };
      ctx.regions.set(reg.name, rState);
      ctx.obj[reg.name] = { state: rState.state, is(s) { return this.state === s; } };
      ctx.varNames.push(reg.name);
    }
    ctx.derived = (ctx.decl.derived || []).map((d) => ({
      name: d.name,
      expr: d.expr,
      fn: compile(d.expr, ctx.varNames, EMPTY_ARRAY),
    }));
    recomputeContext(ctx);
    ctx.lastValues = Object.fromEntries(ctx.varNames.map((name) => [name, ctx.obj[name]]));
    for (const ef of ctx.decl.effects || []) {
      ctx.obj[ef.name] = (...args) => {
        if (destroyed) return;
        runCtxEffect(ctx, ef, args);
      };
    }
    for (const sub of ctx.decl.subscriptions || EMPTY_ARRAY) {
      const srcFn = compile(sub.sourceExpr, ctx.varNames, EMPTY_ARRAY);
      attachSubscription(
        sub,
        (expr) => safeEval(srcFn, ctx.obj, EMPTY_LOCALS, expr),
        (args) => { if (!destroyed) runCtxEffect(ctx, sub.body, args); },
        runtimeCleanups,
      );
    }
  }

  // ---- styles ---------------------------------------------------------------
  // The Rust compiler emits all static CSS (themes, named styles, keyframes,
  // css {} blocks, @hover/@state/@media rules) into `ast.css`, and gives each
  // style a { cls, dynamic: [{ key, expr }] }. Only `dynamic` is touched at
  // runtime, as bindings; `key` may be a CSS property or a custom property.
  const NO_STYLE = Object.freeze({ cls: null, dynamic: [] });
  const compileStyle = (st) => st || NO_STYLE;
  const addClasses = (el, cls) => { if (cls) el.classList.add(...cls.split(' ')); };

  const existingSsrStyle = hydrating ? doc.querySelector('style[data-f4-ssr]') : null;
  let styleEl = existingSsrStyle;
  let ownsStyleEl = false;
  if (!styleEl) {
    styleEl = doc.createElement('style');
    styleEl.setAttribute('data-f4-runtime', String(rid));
    styleEl.textContent = `${baseCss(callbacks)}\n${ast.css || ''}`;
    (doc.head || doc.documentElement).appendChild(styleEl);
    ownsStyleEl = true;
  }
  applyLocale();

  function applyInlineStyle(el, key, val) {
    if (val === undefined || val === null || val === false || val === '') {
      if (key === 'layout') { el.style.removeProperty('display'); el.style.removeProperty('flex-direction'); }
      else el.style.removeProperty(key === 'align' ? 'align-items' : key);
    } else if (key === 'layout') {
      el.style.display = 'flex';
      el.style.flexDirection = val === 'horizontal' ? 'row' : 'column';
    } else if (key === 'align') {
      el.style.alignItems = val;
    } else {
      el.style.setProperty(key, String(val));
    }
  }

  // ---- per-view metadata ---------------------------------------------------
  const viewMeta = new Map();
  /** Does this view's render (or a `let`) call an undeclared host function? */
  function callsImpureHost(decl) {
    if (!impureHostFns.size) return false;
    const text = JSON.stringify([decl.states.map((st) => st.render), decl.derived || [], decl.style || null]);
    for (const id of text.match(/[A-Za-z_$][\w$]*/g) || []) if (impureHostFns.has(id)) return true;
    return false;
  }

  function metaFor(decl) {
    let m = viewMeta.get(decl);
    if (m) return m;
    const propNames = decl.params.map((p) => p.name);
    const storeNames = decl.stores.map((s) => s.name);
    const derivedNames = (decl.derived || []).map((d) => d.name);
    const regionNames = (decl.regions || []).map((r) => r.name);
    const stateParamNames = [];
    // `view Row(check: bool = false)`: defaults for props that aren't given
    const propDefaults = new Map(
      decl.params.filter((p) => p.default !== undefined).map((p) => [p.name, { expr: p.default, fn: compile(p.default, EMPTY_ARRAY, EMPTY_ARRAY) }]),
    );
    const states = new Map();
    for (const s of decl.states) {
      for (const sp of s.params || EMPTY_ARRAY) stateParamNames.push(sp.name);
      states.set(s.name, { decl: s, effects: new Map(s.effects.map((e) => [e.name, e])) });
    }
    const hostStyle = compileStyle(decl.style);
    const varNames = dedupe([...propNames, ...storeNames, ...derivedNames, ...regionNames, ...stateParamNames]);
    const viewExprCache = new Map();
    const compileViewExpr = (expr) => {
      let fn = viewExprCache.get(expr);
      if (!fn) {
        fn = compile(expr, varNames, EMPTY_ARRAY);
        viewExprCache.set(expr, fn);
      }
      return fn;
    };
    const firstState = (decl.initialState && decl.states.find((s) => s.name === decl.initialState)) || decl.states[0] || null;
    m = {
      impure: callsImpureHost(decl),
      decl,
      propNames,
      propDefaults,
      storeNames,
      storeInits: decl.stores.map((st) => ({ name: st.name, expr: st.initExpr, fn: compileViewExpr(st.initExpr) })),
      derivedNames,
      regionNames,
      // `let` values, in order (a later one may use an earlier one)
      derived: (decl.derived || []).map((d) => ({ name: d.name, expr: d.expr, fn: compileViewExpr(d.expr), deps: exprDeps(d.expr) })),
      varNames,
      compile: compileViewExpr,
      states,
      firstState,
      hostStyle,
      hostClassName: hostStyle.cls ? `f4-view-host f4-view-${decl.name} ${hostStyle.cls}` : `f4-view-host f4-view-${decl.name}`,
    };
    viewMeta.set(decl, m);
    return m;
  }

  /** A prop's value, or its declared default when it's undefined. */
  function propValue(meta, name, value) {
    if (value !== undefined) return value;
    const d = meta.propDefaults.get(name);
    return d ? safeEval(d.fn, EMPTY, EMPTY_LOCALS, d.expr) : undefined;
  }

  // `let` values: recomputed before every update and when an effect follows a dirty store write.
  function computeDerived(inst) {
    const derived = inst.meta.derived;
    for (let i = 0; i < derived.length; i++) {
      const d = derived[i];
      inst.vars[d.name] = safeEval(d.fn, inst.vars, EMPTY_LOCALS, d.expr);
    }
  }

  // ---- evaluation helpers --------------------------------------------------
  function safeEval(fn, vars, locals, exprText) {
    try {
      return fn(vars, locals);
    } catch (err) {
      if (catchDepth > 0) throw err;
      if (!warned.has(exprText)) {
        warned.add(exprText);
        console.warn(`FOAR: error evaluating \`${exprText}\`:`, err);
      }
      return undefined;
    }
  }

  function runBindings(bindings, vars, locals) {
    for (let i = 0; i < bindings.length; i++) {
      const b = bindings[i];
      const v = safeEval(b.fn, vars, locals, b.expr);
      // `live` bindings (input value / checked) compare against the DOM itself:
      // the user can change those properties behind the runtime's back.
      if (b.live || v !== b.last) {
        b.last = v;
        b.apply(v);
      }
    }
  }

  // ---- Block range primitives (wrapperless DOM without extra <div>s) -------
  function createRange(label = '') {
    const start = doc.createComment(label);
    const end = doc.createComment('');
    const _frag = doc.createDocumentFragment();
    _frag.append(start, end);
    return { isRange: true, start, end, _frag, el: start };
  }
  function moveRangeNodes(parent, start, end, ref) {
    let cur = start;
    while (cur) {
      const next = cur.nextSibling;
      parent.insertBefore(cur, ref);
      if (cur === end) break;
      cur = next;
    }
  }
  function firstExistingElInBlock(b, parent) {
    if (!b) return null;
    if (!b.isRange) return b.el && b.el.parentNode === parent ? b.el : null;
    const list = b.blocks || EMPTY_ARRAY;
    for (let i = 0; i < list.length; i++) {
      const found = firstExistingElInBlock(list[i], parent);
      if (found) return found;
    }
    return null;
  }
  function lastExistingElInBlock(b, parent) {
    if (!b) return null;
    if (!b.isRange) return b.el && b.el.parentNode === parent ? b.el : null;
    const list = b.blocks || EMPTY_ARRAY;
    for (let i = list.length - 1; i >= 0; i--) {
      const found = lastExistingElInBlock(list[i], parent);
      if (found) return found;
    }
    return null;
  }
  function insertBlockBefore(parent, b, ref) {
    if (!b.isRange) {
      if (b.el.parentNode !== parent || (ref && b.el.nextSibling !== ref)) {
        if (ref) parent.insertBefore(b.el, ref);
        else parent.appendChild(b.el);
      }
      return;
    }
    if (b.start.parentNode === b._frag) {
      if (ref) parent.insertBefore(b._frag, ref);
      else parent.appendChild(b._frag);
    } else {
      moveRangeNodes(parent, b.start, b.end, ref || null);
    }
  }
  function appendBlock(parent, b) {
    if (!b.isRange) {
      if (!hydrating || b.el.parentNode !== parent) parent.appendChild(b.el);
      return;
    }
    if (hydrating) {
      const first = firstExistingElInBlock(b, parent);
      if (first) {
        const last = lastExistingElInBlock(b, parent);
        parent.insertBefore(b.start, first);
        parent.insertBefore(b.end, last.nextSibling);
        // Any non-claimed sub-blocks still sitting in _frag get anchored properly
        for (const ch of b.blocks || EMPTY_ARRAY) {
          if (ch.isRange && ch.start.parentNode !== parent) appendBlock(parent, ch);
        }
        return;
      }
      parent.insertBefore(b._frag, hyCursor || null);
      return;
    }
    insertBlockBefore(parent, b, null);
  }
  function moveBlockBefore(parent, b, cursor, canMove) {
    if (!b.isRange) {
      const n = b.el;
      if (n === cursor) return cursor.nextSibling;
      if (canMove && n.parentNode === parent) parent.moveBefore(n, cursor);
      else parent.insertBefore(n, cursor);
      return cursor;
    }
    if (b.start === cursor) return b.end.nextSibling;
    if (b.start.parentNode === b._frag) {
      parent.insertBefore(b._frag, cursor);
    } else {
      moveRangeNodes(parent, b.start, b.end, cursor);
    }
    return cursor;
  }
  function removeBlock(b) {
    if (!b.isRange) {
      b.el.remove();
      return;
    }
    let cur = b.start;
    while (cur) {
      const next = cur.nextSibling;
      cur.remove();
      if (cur === b.end) break;
      cur = next;
    }
  }
  function collectBlockElements(blocks, out = []) {
    for (let i = 0; i < blocks.length; i++) {
      const b = blocks[i];
      if (!b) continue;
      if (!b.isRange) {
        if (b.el && b.el.nodeType === 1) out.push(b.el);
      } else {
        for (let cur = b.start.nextSibling; cur && cur !== b.end; cur = cur.nextSibling) {
          if (cur.nodeType === 1) out.push(cur);
        }
      }
    }
    return out;
  }
  function snapshotMorphRects(blocks) {
    const map = new Map();
    const els = collectBlockElements(blocks);
    for (const rootEl of els) {
      if (rootEl.dataset?.f4Morph && rootEl.getBoundingClientRect) {
        map.set(rootEl.dataset.f4Morph, rootEl.getBoundingClientRect());
      }
      if (rootEl.querySelectorAll) {
        for (const m of rootEl.querySelectorAll('[data-f4-morph]')) {
          if (m.getBoundingClientRect) map.set(m.dataset.f4Morph, m.getBoundingClientRect());
        }
      }
    }
    return map;
  }
  function applyMorphFlip(blocks, prevRects, duration = 220, easing = 'cubic-bezier(0.22, 1, 0.36, 1)') {
    if (!prevRects || prevRects.size === 0 || motionDisabled()) return;
    const els = collectBlockElements(blocks);
    const targets = [];
    for (const rootEl of els) {
      if (rootEl.dataset?.f4Morph) targets.push(rootEl);
      if (rootEl.querySelectorAll) {
        for (const m of rootEl.querySelectorAll('[data-f4-morph]')) targets.push(m);
      }
    }
    for (const el of targets) {
      const id = el.dataset.f4Morph;
      const oldR = prevRects.get(id);
      if (!oldR || typeof el.animate !== 'function' || !el.getBoundingClientRect) continue;
      const newR = el.getBoundingClientRect();
      if (!newR.width || !newR.height) continue;
      const dx = oldR.left - newR.left;
      const dy = oldR.top - newR.top;
      const sx = oldR.width / newR.width;
      const sy = oldR.height / newR.height;
      if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5 && Math.abs(sx - 1) < 0.01 && Math.abs(sy - 1) < 0.01) continue;
      try {
        el.animate(
          [
            { transformOrigin: 'top left', transform: `translate(${dx}px, ${dy}px) scale(${sx}, ${sy})` },
            { transformOrigin: 'top left', transform: 'none' },
          ],
          { duration, easing },
        );
      } catch {}
    }
  }

  // ---- instances -----------------------------------------------------------
  function createInstance(key, decl, props, parentEmitter, parentInst, slotCtx = null) {
    const meta = metaFor(decl);
    const vars = {};
    for (const p of meta.propNames) vars[p] = propValue(meta, p, props[p]);
    const inst = {
      key,
      viewName: decl.name,
      decl,
      meta,
      vars,
      state: meta.firstState ? meta.firstState.name : 'Initial',
      mountedState: null,
      statePayload: EMPTY_ARRAY,
      stateGen: 0,
      stateAbort: null,
      stateCleanups: [],
      regions: new Map(),
      _prevFocus: null,
      parentEmitter,
      parentInst,
      slotCtx,
      host: null,
      range: null,
      isWrapperless: false,
      badgeState: null,
      hostBindings: EMPTY_ARRAY,
      blocks: EMPTY_ARRAY,
      dirtyVars: null,
      subtreeDirty: false,
      disposed: false,
      helpers: null,
    };
    const savedInst = hydrating && initialInstances && initialInstances[key];
    if (savedInst && savedInst.state && meta.states.has(savedInst.state)) {
      inst.state = savedInst.state;
    }
    for (const reg of decl.regions || EMPTY_ARRAY) {
      const rInit = reg.initialState || reg.states[0]?.name || 'Initial';
      const rRec = { decl: reg, state: rInit, states: new Map(reg.states.map((rs) => [rs.name, rs])) };
      inst.regions.set(reg.name, rRec);
      vars[reg.name] = { state: rInit, is(s) { return this.state === s; } };
    }
    const initLocals = EMPTY_LOCALS;
    for (let i = 0; i < meta.storeInits.length; i++) {
      const st = meta.storeInits[i];
      if (savedInst && savedInst.stores && Object.prototype.hasOwnProperty.call(savedInst.stores, st.name)) {
        vars[st.name] = savedInst.stores[st.name];
      } else {
        vars[st.name] = safeEval(st.fn, vars, initLocals, st.expr);
      }
    }
    if (meta.derived.length) computeDerived(inst);
    instances.set(key, inst);
    return inst;
  }

  function markDirty(inst, varName) {
    if (varName) {
      if (!inst.dirtyVars) inst.dirtyVars = new Set();
      inst.dirtyVars.add(varName);
    }
    for (let p = inst; p && !p.subtreeDirty; p = p.parentInst) {
      p.subtreeDirty = true;
    }
  }

  function transitionRegion(inst, regName, nextState) {
    const reg = inst.regions.get(regName);
    if (!reg || reg.state === nextState) return;
    const prevRs = reg.states.get(reg.state);
    if (prevRs?.onExit) runEffect(inst, prevRs.onExit, [], regName);
    const from = reg.state;
    reg.state = nextState;
    inst.vars[regName] = { state: nextState, is(s) { return this.state === s; } };
    markDirty(inst, regName);
    callbacks.onTransition?.({ instanceKey: inst.key, viewName: `${inst.viewName}.${regName}`, from, to: nextState });
    const nextRs = reg.states.get(nextState);
    if (nextRs?.onEnter) runEffect(inst, nextRs.onEnter, [], regName);
    invalidate();
  }

  function applyStoreWriteback(inst, out) {
    if (!out) return;
    const storeNames = inst.meta.storeNames;
    let changed = 0;
    for (let i = 0; i < storeNames.length; i++) {
      const name = storeNames[i];
      if (inst.vars[name] !== out[i]) {
        inst.vars[name] = out[i];
        markDirty(inst, name);
        changed++;
      }
    }
    if (changed === 0 && storeNames.length > 0) {
      if (emitDepth > 0) {
        for (let i = 0; i < storeNames.length; i++) {
          const v = inst.vars[storeNames[i]];
          if (v !== null && typeof v === 'object') markDirty(inst, storeNames[i]);
        }
      } else {
        markDirty(inst, '*');
      }
    }
  }

  function makeHelpers(inst, activeRegion = null) {
    const __transition = (next, payloadArgs) => {
      if (typeof next === 'string' && next.includes('.')) {
        const [rName, rState] = next.split('.');
        if (inst.regions.has(rName)) {
          transitionRegion(inst, rName, rState);
          return;
        }
      }
      if (activeRegion && inst.regions.get(activeRegion)?.states.has(next)) {
        transitionRegion(inst, activeRegion, next);
        return;
      }
      const from = inst.state;
      inst.state = next;
      inst.statePayload = Array.isArray(payloadArgs) ? payloadArgs : EMPTY_ARRAY;
      markDirty(inst, null);
      callbacks.onTransition?.({ instanceKey: inst.key, viewName: inst.viewName, from, to: next, payload: inst.statePayload });
      invalidate();
    };
    const __emit = (event, payload) => {
      markDirty(inst, '*');
      callbacks.onEmit?.({ instanceKey: inst.key, viewName: inst.viewName, event, payload });
      if (inst.parentEmitter) {
        emitDepth++;
        try {
          inst.parentEmitter(event, payload);
        } finally {
          emitDepth--;
        }
      }
    };
    const __asyncTransition = (apiName, apiArgs, next) => {
      const from = inst.state;
      inst.state = next;
      inst.statePayload = EMPTY_ARRAY;
      markDirty(inst, null);
      callbacks.onTransition?.({
        instanceKey: inst.key,
        viewName: inst.viewName,
        from,
        to: next,
        asyncCall: `${apiName}(${apiArgs.map((a) => JSON.stringify(a)).join(', ')})`,
      });
      invalidate();

      const finishOk = (result) => {
        if (destroyed || inst.disposed || inst.state !== next) return;
        const st = inst.meta.states.get(next);
        if (st && st.decl.onExit) {
          runEffect(inst, st.decl.onExit, result === undefined ? [] : [result]);
          invalidate();
        }
      };
      const finishErr = (err) => {
        if (destroyed || inst.disposed || inst.state !== next) return;
        const st = inst.meta.states.get(next);
        if (st && st.decl.onError) {
          runEffect(inst, st.decl.onError, [err?.message || String(err)]);
          invalidate();
        } else {
          console.error(`FOAR: binding ${apiName} failed:`, err);
          finishOk(undefined);
        }
      };
      const binding = callbacks.bindings && callbacks.bindings[apiName];
      if (typeof binding === 'function') {
        Promise.resolve()
          .then(() => binding(...apiArgs))
          .then(finishOk, finishErr);
      } else {
        const t = setTimeout(() => {
          asyncTimers.delete(t);
          finishOk(undefined);
        }, callbacks.asyncDelay ?? 1400);
        asyncTimers.add(t);
      }
    };
    // Structured async concurrency: auto-cancels stale completions if the view exits the state or disposes!
    const __spawn = (work, onOk, onErr) => {
      const gen = inst.stateGen;
      const sig = inst.stateAbort?.signal;
      Promise.resolve()
        .then(() => (typeof work === 'function' ? work(sig) : work))
        .then(
          (val) => {
            if (destroyed || inst.disposed || inst.stateGen !== gen) return;
            const out = onOk ? onOk(val) : null;
            applyStoreWriteback(inst, out);
            invalidate();
          },
          (err) => {
            if (destroyed || inst.disposed || inst.stateGen !== gen) return;
            if (onErr) {
              const out = onErr(err?.message || String(err));
              applyStoreWriteback(inst, out);
              invalidate();
            } else {
              console.error(`FOAR: unhandled spawn error in ${inst.viewName}.${inst.state}:`, err);
            }
          },
        );
    };
    return [__transition, __emit, __asyncTransition, __spawn];
  }

  function runEffect(inst, eff, args, activeRegion = null) {
    if (contexts.size > 0) recomputeAllContexts();
    const { storeNames, propNames, derivedNames, regionNames } = inst.meta;
    if (derivedNames.length && (inst.dirtyVars || pendingGlobalChanges.size > 0)) {
      computeDerived(inst);
    }
    const st = inst.meta.states.get(inst.state);
    const spNames = (st?.decl.params || EMPTY_ARRAY).map((p) => p.name);
    const readOnly = derivedNames.length || regionNames.length || spNames.length
      ? dedupe([...propNames, ...derivedNames, ...regionNames, ...spNames])
      : propNames;
    const helpers = activeRegion
      ? makeHelpers(inst, activeRegion)
      : (inst.helpers || (inst.helpers = makeHelpers(inst)));
    const c = compileEffectWithPrecompiled(eff, storeNames, readOnly, externNames, effectCache, staticProgram);
    const { fn, names, paramNames } = c;
    const vals = [];
    for (let i = 0; i < names.length; i++) {
      const n = names[i];
      const pi = paramNames.indexOf(n);
      vals.push(pi !== -1 ? args[pi] : inst.vars[n]);
    }
    vals.push(helpers[0], helpers[1], helpers[2], helpers[3]);
    for (const n of c.externs) vals.push(externs[n]);
    try {
      const out = c.staticFn
        ? c.staticFn(inst.vars, args, helpers, externs)
        : fn.apply(null, vals);
      applyStoreWriteback(inst, out);
    } catch (err) {
      console.error(`FOAR: error in effect ${inst.viewName}.${inst.state}.${eff.name || 'on_exit'}:`, err);
    }
  }

  function invokeEffect(inst, effectName, argValue, spreadArgs = false) {
    if (inst.disposed) return;
    const argsList = spreadArgs
      ? (Array.isArray(argValue) ? argValue : EMPTY_ARRAY)
      : (argValue === undefined ? EMPTY_ARRAY : [argValue]);
    if (effectName && effectName.includes('.')) {
      const [prefix, efName] = effectName.split('.');
      const reg = inst.regions.get(prefix);
      if (reg) {
        const rs = reg.states.get(reg.state);
        const eff = rs?.effects?.find((e) => e.name === efName);
        if (eff) {
          callbacks.onEffect?.({ instanceKey: inst.key, viewName: `${inst.viewName}.${prefix}`, state: reg.state, effect: efName, arg: argValue });
          runEffect(inst, eff, argsList, prefix);
          invalidate();
        }
        return;
      }
      const ctx = contexts.get(prefix);
      if (ctx && typeof ctx.obj[efName] === 'function') {
        ctx.obj[efName](...argsList);
      }
      return;
    }
    const st = inst.meta.states.get(inst.state);
    if (!st) return;
    const eff = st.effects.get(effectName);
    if (!eff) return;
    callbacks.onEffect?.({
      instanceKey: inst.key,
      viewName: inst.viewName,
      state: inst.state,
      effect: effectName,
      arg: argValue,
    });
    runEffect(inst, eff, argsList);
    invalidate();
  }

  // Compact DOM factory helpers for AOT-compiled static render trees (`staticProgram.factories`)
  const directFactoryHelpers = {
    leaf(inst, tag, cls, txtExpr, isBtn) {
      const el = doc.createElement(tag);
      el.className = cls;
      if (isBtn) el.type = 'button';
      if (txtExpr == null) return { el, deps: EMPTY_SET, update: NOOP, dispose: NOOP };
      const lit = staticStringLiteral(txtExpr);
      if (lit !== null) {
        el.textContent = lit;
        return { el, deps: EMPTY_SET, update: NOOP, dispose: NOOP };
      }
      const fn = inst.meta.compile(txtExpr);
      const deps = exprDeps(txtExpr);
      let last = safeEval(fn, inst.vars, EMPTY_LOCALS, txtExpr);
      el.textContent = last ?? '';
      return {
        el,
        deps,
        update(changes) {
          if (changes && !needsUpdate(deps, changes)) return;
          const v = safeEval(fn, inst.vars, EMPTY_LOCALS, txtExpr);
          if (v !== last) { last = v; el.textContent = v ?? ''; }
        },
        dispose: NOOP,
      };
    },
    box(inst, tag, cls, kids, isBtn) {
      const el = doc.createElement(tag);
      el.className = cls;
      if (isBtn) el.type = 'button';
      for (let i = 0; i < kids.length; i++) appendBlock(el, kids[i]);
      const deps = blockDeps(kids);
      return {
        el,
        deps,
        update(changes) {
          if (changes && !needsUpdate(deps, changes)) return;
          for (let i = 0; i < kids.length; i++) kids[i].update(changes);
        },
        dispose() { for (let i = 0; i < kids.length; i++) kids[i].dispose(); },
      };
    },
  };

  function mountInstance(inst, isRoot = false, hasHostAttrs = false) {
    const meta = inst.meta;
    const wrapperless = !isRoot && inst.decl.wrapperless === true && !badges && !hasHostAttrs && !(inst.decl.animations && inst.decl.animations.length);
    if (wrapperless) {
      inst.isWrapperless = true;
      inst.range = createRange(`v:${inst.viewName}`);
      inst.host = null;
      inst.hostBindings = EMPTY_ARRAY;
      mountState(inst);
      // Fire initial region onEnter hooks
      for (const [rName, reg] of inst.regions) {
        const rs = reg.states.get(reg.state);
        if (rs?.onEnter) runEffect(inst, rs.onEnter, [], rName);
      }
      return inst.range;
    }

    const { el: host, claimed } = claim('div');
    if (!claimed) {
      host.className = meta.hostClassName;
      host.setAttribute('data-key', inst.key); // which instance this is (host code, devtools)
    }

    enterHydrate(host, claimed);
    // Topology badge is dev tooling (4 extra nodes per view); opt-in via callbacks.badges.
    if (badges) {
      const badge = doc.createElement('div');
      badge.className = 'f4-topology-badge';
      const bView = doc.createElement('span');
      bView.className = 'f4-badge-view';
      bView.textContent = inst.viewName;
      const bDot = doc.createElement('span');
      bDot.className = 'f4-badge-dot';
      const bState = doc.createElement('span');
      bState.className = 'f4-badge-state';
      badge.append(bView, bDot, bState);
      host.appendChild(badge);
      inst.badgeState = bState;
    }
    inst.host = host;
    if (meta.hostStyle.dynamic.length > 0) {
      inst.hostBindings = meta.hostStyle.dynamic.map((d) => ({
        fn: compile(d.expr, meta.varNames, EMPTY_ARRAY),
        expr: d.expr,
        last: UNSET,
        apply: (v) => applyInlineStyle(host, d.key, v),
      }));
      runBindings(inst.hostBindings, inst.vars, EMPTY_LOCALS);
    } else {
      inst.hostBindings = EMPTY_ARRAY;
    }
    mountState(inst);
    for (const [rName, reg] of inst.regions) {
      const rs = reg.states.get(reg.state);
      if (rs?.onEnter) runEffect(inst, rs.onEnter, [], rName);
    }
    leaveHydrate();
    return host;
  }

  function mountState(inst) {
    const st = inst.meta.states.get(inst.state) || (inst.meta.firstState && inst.meta.states.get(inst.meta.firstState.name));
    inst.mountedState = inst.state;
    inst.stateGen++;
    inst.stateAbort = typeof AbortController !== 'undefined' ? new AbortController() : null;
    if (inst.host) inst.host.setAttribute('data-state-name', inst.state);
    if (inst.badgeState) inst.badgeState.textContent = inst.state;
    if (st) {
      // Bind typed state payload parameters into inst.vars
      const sp = st.decl.params || EMPTY_ARRAY;
      for (let i = 0; i < sp.length; i++) {
        inst.vars[sp[i].name] = inst.statePayload[i];
      }
      if (sp.length && inst.meta.derived.length) computeDerived(inst);

      const factory = !hydrating && staticProgram.factories?.[inst.viewName]?.[st.decl.name];
      let blocks;
      if (typeof factory === 'function') {
        blocks = factory(directFactoryHelpers, inst);
      } else {
        const render = st.decl.render;
        const len = render.length;
        blocks = new Array(len);
        for (let i = 0; i < len; i++) {
          blocks[i] = mountNode(render[i], inst, EMPTY_ARRAY, EMPTY_LOCALS, idxStr(i));
        }
      }
      if (inst.isWrapperless) {
        if (blocks.length === 1 && blocks[0] && blocks[0].el && !blocks[0].isRange && blocks[0].el.nodeType === 1) {
          addClasses(blocks[0].el, `f4-view-${inst.viewName}`);
        }
        inst.range.blocks = blocks;
        if (!hydrating) {
          const parent = inst.range.end.parentNode;
          if (parent) {
            for (let i = 0; i < blocks.length; i++) insertBlockBefore(parent, blocks[i], inst.range.end);
          }
        }
      } else {
        const host = inst.host;
        for (let i = 0; i < blocks.length; i++) appendBlock(host, blocks[i]);
      }
      inst.blocks = blocks;

      // State-level declarative `a11y { ... }` block
      const a11y = st.decl.a11y;
      if (a11y) {
        if (a11y.restoreFocus) inst._prevFocus = doc.activeElement;
        if (inst.host) {
          if (a11y.role) inst.host.setAttribute('role', a11y.role);
          if (a11y.modal) inst.host.setAttribute('aria-modal', 'true');
          if (a11y.busy !== undefined) inst.host.setAttribute('aria-busy', String(Boolean(a11y.busy)));
          if (a11y.label) {
            const lbl = safeEval(inst.meta.compile(a11y.label), inst.vars, EMPTY_LOCALS, a11y.label);
            setAttr(inst.host, 'aria-label', lbl);
          }
        }
        if (a11y.announce) {
          const msg = safeEval(inst.meta.compile(a11y.announce), inst.vars, EMPTY_LOCALS, a11y.announce);
          if (msg) announce(msg, a11y.live || 'polite');
        }
        if (a11y.focus) {
          const tgt = a11y.focus;
          queueMicrotask(() => { if (!destroyed && !inst.disposed) focus(tgt); });
        }
      }

      // First-class state-scoped reactive subscriptions (`on_interval` / `subscribe`)
      const gen = inst.stateGen;
      for (const sub of st.decl.subscriptions || EMPTY_ARRAY) {
        const srcFn = inst.meta.compile(sub.sourceExpr);
        attachSubscription(
          sub,
          (expr) => safeEval(srcFn, inst.vars, EMPTY_LOCALS, expr),
          (args) => {
            if (!destroyed && !inst.disposed && inst.stateGen === gen) {
              runEffect(inst, sub.body, args);
              invalidate();
            }
          },
          inst.stateCleanups,
        );
      }
    } else {
      inst.blocks = EMPTY_ARRAY;
      if (inst.isWrapperless) inst.range.blocks = EMPTY_ARRAY;
    }
    if (st && st.decl.onEnter) {
      const prevState = inst.state;
      const prevStores = inst.meta.storeNames.map((n) => inst.vars[n]);
      runEffect(inst, st.decl.onEnter, []);
      const changed = inst.state !== prevState || inst.meta.storeNames.some((n, i) => inst.vars[n] !== prevStores[i]);
      if (changed) invalidate();
    }
  }

  function unmountState(inst) {
    inst.stateGen++;
    if (inst.stateAbort) {
      try { inst.stateAbort.abort(); } catch {}
      inst.stateAbort = null;
    }
    if (inst.stateCleanups.length) {
      for (const clean of inst.stateCleanups) {
        try { clean(); } catch {}
      }
      inst.stateCleanups.length = 0;
    }
    const prevSt = inst.mountedState ? inst.meta.states.get(inst.mountedState) : null;
    if (prevSt && prevSt.decl.onUnmount) {
      runEffect(inst, prevSt.decl.onUnmount, []);
    }
    if (prevSt?.decl.a11y) {
      if (inst.host) {
        if (prevSt.decl.a11y.role) inst.host.removeAttribute('role');
        if (prevSt.decl.a11y.modal) inst.host.removeAttribute('aria-modal');
        if (prevSt.decl.a11y.busy !== undefined) inst.host.removeAttribute('aria-busy');
        if (prevSt.decl.a11y.label) inst.host.removeAttribute('aria-label');
      }
      if (prevSt.decl.a11y.restoreFocus && inst._prevFocus?.isConnected && typeof inst._prevFocus.focus === 'function') {
        const pf = inst._prevFocus;
        inst._prevFocus = null;
        queueMicrotask(() => { if (pf.isConnected) pf.focus(); });
      }
    }
    for (const b of inst.blocks) {
      b.dispose();
      removeBlock(b);
    }
    inst.blocks = [];
    if (inst.isWrapperless && inst.range) inst.range.blocks = EMPTY_ARRAY;
    if (prevSt?.decl.params) {
      for (const sp of prevSt.decl.params) delete inst.vars[sp.name];
    }
  }

  function updateInstance(inst, globalChanges = null) {
    const hasGlobals = Boolean(globalChanges && globalChanges.size > 0);
    if (!inst.subtreeDirty && !inst.dirtyVars && !hasGlobals && inst.mountedState === inst.state && !inst.slotCtx && !inst.meta.impure) {
      return;
    }
    // a view calling undeclared host functions re-evaluates all of its bindings
    let changes = inst.meta.impure ? STAR_SET : inst.dirtyVars;
    if (hasGlobals && changes !== STAR_SET) {
      changes = changes ? new Set(changes) : new Set();
      for (const g of globalChanges) changes.add(g);
    }
    inst.dirtyVars = null;
    if (inst.meta.derived.length && (changes || inst.mountedState !== inst.state)) {
      for (let i = 0; i < inst.meta.derived.length; i++) {
        const d = inst.meta.derived[i];
        const next = safeEval(d.fn, inst.vars, EMPTY_LOCALS, d.expr);
        if (next !== inst.vars[d.name]) {
          inst.vars[d.name] = next;
          if (changes === STAR_SET) continue;
          if (!changes) changes = new Set();
          changes.add(d.name);
        }
      }
    }
    if (inst.mountedState !== inst.state) {
      const fromState = inst.mountedState;
      const toState = inst.state;
      const edgeAnim = matchStateAnim(inst.decl.animations, fromState, toState);
      const reduced = motionDisabled();
      const morphBefore = !reduced ? snapshotMorphRects(inst.blocks) : null;
      inst.subtreeDirty = false;
      if (edgeAnim) {
        const exitPreset = reduced ? (edgeAnim.reduced || null) : edgeAnim.exit;
        if (exitPreset) {
          const spec = { preset: exitPreset, duration: edgeAnim.duration, easing: edgeAnim.easing };
          for (const el of collectBlockElements(inst.blocks)) runExitMotion(el, spec);
        }
      }
      unmountState(inst);
      mountState(inst);
      if (edgeAnim) {
        const enterPreset = reduced ? (edgeAnim.reduced || null) : edgeAnim.enter;
        if (enterPreset) {
          const spec = { preset: enterPreset, duration: edgeAnim.duration, easing: edgeAnim.easing };
          for (const el of collectBlockElements(inst.blocks)) runEnterMotion(el, spec);
        }
      }
      if (morphBefore && morphBefore.size > 0) {
        applyMorphFlip(inst.blocks, morphBefore, edgeAnim?.duration || 220, EASING_ALIASES[edgeAnim?.easing] || edgeAnim?.easing || 'cubic-bezier(0.22, 1, 0.36, 1)');
      }
      // freshly mounted blocks already reflect current vars
      if (inst.hostBindings.length) runBindings(inst.hostBindings, inst.vars, EMPTY_LOCALS);
      return;
    }
    if (changes && changes.size > 0 && inst.hostBindings.length > 0) {
      runBindings(inst.hostBindings, inst.vars, EMPTY_LOCALS);
    }
    const childChanges = changes || EMPTY_SET;
    for (const b of inst.blocks) b.update(childChanges);
    inst.subtreeDirty = false;
  }

  function disposeInstance(inst) {
    if (inst.disposed) return;
    inst.stateGen++;
    if (inst.stateAbort) {
      try { inst.stateAbort.abort(); } catch {}
      inst.stateAbort = null;
    }
    if (inst.stateCleanups.length) {
      for (const clean of inst.stateCleanups) {
        try { clean(); } catch {}
      }
      inst.stateCleanups.length = 0;
    }
    const activeSt = inst.mountedState ? inst.meta.states.get(inst.mountedState) : null;
    if (activeSt && activeSt.decl.onUnmount) {
      runEffect(inst, activeSt.decl.onUnmount, []);
    }
    for (const b of inst.blocks) b.dispose();
    inst.blocks = [];
    if (inst.decl.onUnmount) {
      runEffect(inst, inst.decl.onUnmount, []);
    }
    inst.disposed = true;
    instances.delete(inst.key);
  }

  // ---- blocks --------------------------------------------------------------
  function mountNode(node, inst, localNames, locals, path) {
    if (viewMap.has(node.tag)) return mountSubView(node, inst, localNames, locals, path);
    if (node.tag === 'List') return mountList(node, inst, localNames, locals, path);
    if (node.tag === 'VirtualList') return mountVirtualList(node, inst, localNames, locals, path);
    if (node.tag === 'If') return mountIf(node, inst, localNames, locals, path);
    if (node.tag === 'Match') return mountMatch(node, inst, localNames, locals, path);
    if (node.tag === 'Router') return mountRouter(node, inst, localNames, locals, path);
    if (node.tag === 'Slot') return mountSlot(node, inst, localNames, locals, path);
    if (node.tag === 'Portal') return mountPortal(node, inst, localNames, locals, path);
    if (node.tag === 'Catch') return mountCatch(node, inst, localNames, locals, path);
    if (node.tag === 'Island') return mountIsland(node, inst, localNames, locals, path);
    return mountElement(node, inst, localNames, locals, path);
  }

  function mountIsland(node, inst, localNames, locals, path) {
    const c = claim('div');
    const el = c.el;
    if (!c.claimed) {
      el.className = 'f4-island';
      el.style.display = 'contents';
    }
    enterHydrate(el, c.claimed);
    const children = node.children.map((ch, i) => mountNode(ch, inst, localNames, locals, `${path}/isl${i}`));
    for (const ch of children) appendBlock(el, ch);
    leaveHydrate();
    return {
      el,
      update(changes) { for (const ch of children) ch.update(changes); },
      dispose() { for (const ch of children) ch.dispose(); },
    };
  }

  // Several handlers can share a DOM type on one element (on_enter + on_key_down,
  // the keyboard fallback of clickable rows): run them all. The element passes
  // the event on to its parent only if every one of them returned false.
  function addHandler(map, type, fn) {
    const prev = map[type];
    map[type] = prev
      ? (e) => {
          const a = prev(e);
          const b = fn(e);
          return a === false && b === false ? false : undefined;
        }
      : fn;
  }

  // Invoke a handler spec: plain string `"Save"`, `{ handler: "Pick", args: ["id"] }`, or `{ inline: "(e) => ..." }`.
  function makeEventRunner(spec, inst, localNames, locals) {
    if (typeof spec === 'string') {
      return (payload) => invokeEffect(inst, spec, payload);
    }
    if (spec && typeof spec === 'object') {
      if (typeof spec.handler === 'string') {
        const argFns = (spec.args || EMPTY_ARRAY).map((ex) => ({
          expr: ex,
          fn: localNames === EMPTY_ARRAY ? inst.meta.compile(ex) : compile(ex, inst.meta.varNames, localNames),
        }));
        return (payload) => {
          const evaluated = argFns.map((a) => safeEval(a.fn, inst.vars, locals, a.expr));
          if (evaluated.length === 0 && payload !== undefined) {
            invokeEffect(inst, spec.handler, payload);
          } else {
            invokeEffect(inst, spec.handler, evaluated, true);
          }
        };
      }
      if (typeof spec.inline === 'string') {
        const fn = localNames === EMPTY_ARRAY ? inst.meta.compile(spec.inline) : compile(spec.inline, inst.meta.varNames, localNames);
        return (payload) => {
          const res = safeEval(fn, inst.vars, locals, spec.inline);
          if (typeof res === 'function') res(payload);
          invalidate();
        };
      }
    }
    return NOOP;
  }

  function registerEvents(el, node, inst, localNames = EMPTY_ARRAY, locals = EMPTY_LOCALS) {
    let map = el[HANDLERS] || null;
    let cap = null;
    const evs = node.events;
    for (const evName in evs) {
      const spec = evs[evName];
      const { base, capture } = eventName(evName);
      const domType = EVENT_MAP[base];
      if (!domType) continue;
      if (node.tag === 'Link' && base === 'on_click' && !capture) continue; // Link's own click navigates, then runs it
      if (node.tag === 'Dialog' && base === 'on_close' && !capture) continue; // Escape → on_close (see 'Dialog')
      const run = makeEventRunner(spec, inst, localNames, locals);
      if (capture) {
        cap = cap || {};
        addHandler(cap, domType, (e) => run(foarEvent(e, el)));
        useType(domType);
        continue;
      }
      map = map || {};
      // FOAR's drag payloads and on_resize have their own plumbing (onDrag, ResizeObserver)
      if (!FOAR_DRAG.has(base) && base !== 'on_resize') useType(domType);
      switch (base) {
        case 'on_input':
          // RichText reports its HTML; Slider reports a Number; form controls their value.
          addHandler(map, 'input', () => run(node.tag === 'RichText' ? el.innerHTML : node.tag === 'Slider' ? Number(el.value) : el.value));
          break;
        case 'on_submit':
          addHandler(map, 'submit', (e) => {
            e.preventDefault();
            run();
          });
          break;
        case 'on_blur':
          addHandler(map, 'focusout', () => run(el.value));
          break;
        case 'on_context_menu':
          addHandler(map, 'contextmenu', (e) => {
            // Shift+right-click keeps the browser's own menu (spelling, inspect...).
            if (e.shiftKey) return false;
            e.preventDefault();
            // Opened from the keyboard (Shift+F10 / Menu key): no pointer position.
            let x = e.clientX;
            let y = e.clientY;
            if (!x && !y) {
              const r = el.getBoundingClientRect();
              x = r.left + 16;
              y = r.bottom;
            }
            run({ x, y });
          });
          break;
        case 'on_drop':
          dropTargets.set(el, () => (payload) => run(payload));
          break;
        case 'on_drag_start':
        case 'on_drag_end':
          map[domType] = (payload) => run(payload);
          break;
        case 'on_change':
          addHandler(map, 'change', (e) => run(node.tag === 'Checkbox' ? e.target.checked : e.target.value));
          break;
        case 'on_enter':
          addHandler(map, 'keydown', (e) => {
            if (e.key !== 'Enter' || e.isComposing) return false;
            e.preventDefault();
            run();
          });
          break;
        case 'on_resize':
          observeResize(el, (size) => run(size));
          break;
        default:
          // every other event: the FOAR event object (React's SyntheticEvent, snake_case)
          addHandler(map, domType, (e) => run(foarEvent(e, el)));
      }
    }
    // Clickable non-controls are reachable and operable from the keyboard
    // (WCAG 2.1.1): tabindex 0, role=button, Enter/Space activate — unless `interactive: false`.
    const tag = node.tag;
    const interactiveOptOut = node.namedArgs.interactive !== undefined
      && !safeEval(compile(node.namedArgs.interactive, inst.meta.varNames, localNames), inst.vars, locals, node.namedArgs.interactive);
    if (
      !interactiveOptOut &&
      map?.click &&
      evs.on_click &&
      tag !== 'Button' &&
      tag !== 'Input' &&
      tag !== 'TextArea' &&
      tag !== 'Select' &&
      tag !== 'Link' &&
      tag !== 'Checkbox' &&
      tag !== 'Slider' &&
      tag !== 'RichText' &&
      tag !== 'Summary'
    ) {
      if (!el.hasAttribute('tabindex')) el.tabIndex = 0;
      if (!el.hasAttribute('role')) el.setAttribute('role', 'button');
      const click = map.click;
      addHandler(map, 'keydown', (e) => {
        if (e.target !== el || e.defaultPrevented || (e.key !== 'Enter' && e.key !== ' ')) return false;
        e.preventDefault();
        click(e);
      });
      useType('keydown');
    }
    if (map) el[HANDLERS] = map;
    if (cap) el[CAPTURE] = cap;
  }

  function getNodePlan(node) {
    let plan = nodePlanCache.get(node);
    if (plan) return plan;
    const sc = compileStyle(node.style);
    const na = node.namedArgs;
    let dataAttrs = null;
    for (const argName in na) {
      if (argName.startsWith('data_') && argName.length > 5) {
        if (!dataAttrs) dataAttrs = [];
        dataAttrs.push([prefixedAttr('data', argName.slice(5)), na[argName]]);
      }
    }
    const hasCommonAttrs = Boolean(
      na.title !== undefined ||
      na.label !== undefined ||
      na.role !== undefined ||
      na.tab_index !== undefined ||
      na.id !== undefined ||
      na.disabled !== undefined ||
      na.class !== undefined ||
      na.aria !== undefined ||
      na.data !== undefined ||
      na.attrs !== undefined ||
      na.drag !== undefined ||
      dataAttrs !== null,
    );
    let hasEvents = false;
    for (const _ in node.events) {
      hasEvents = true;
      break;
    }
    plan = {
      sc,
      scCls: sc.cls,
      hasCommonAttrs,
      dataAttrs,
      hasEvents,
      hasAutofocus: na.autofocus !== undefined,
    };
    nodePlanCache.set(node, plan);
    return plan;
  }

  function mountElement(node, inst, localNames, locals, path) {
    const vn = inst.meta.varNames;
    const isDefaultScope = localNames === EMPTY_ARRAY;
    const plan = getNodePlan(node);
    const sc = plan.sc;
    const scCls = plan.scCls;
    const withCls = (base) => (scCls ? `${base} ${scCls}` : base);
    const bindings = [];
    const bind = (expr, apply, live = false) =>
      bindings.push({
        fn: isDefaultScope ? inst.meta.compile(expr) : compile(expr, vn, localNames),
        expr,
        apply,
        last: UNSET,
        live,
      });
    const mountChildrenInto = (parentEl, claimed) => {
      const prevRestricted = inRestrictedParent;
      inRestrictedParent = RESTRICTED_HTML_PARENTS.has((parentEl.tagName || '').toUpperCase());
      enterHydrate(parentEl, claimed);
      const rawChildren = node.children;
      const cLen = rawChildren.length;
      const out = new Array(cLen);
      try {
        for (let i = 0; i < cLen; i++) {
          const ch = mountNode(rawChildren[i], inst, localNames, locals, `${path}/${idxStr(i)}`);
          out[i] = ch;
          appendBlock(parentEl, ch);
        }
      } finally {
        leaveHydrate();
        inRestrictedParent = prevRestricted;
      }
      return out;
    };
    const bindTextOrChildren = (parentEl, claimed, textExpr, fallbackText = null) => {
      if (node.children.length > 0) {
        children = mountChildrenInto(parentEl, claimed);
      } else if (textExpr !== undefined) {
        const lit = staticStringLiteral(textExpr);
        if (lit !== null) {
          if (!claimed) parentEl.textContent = lit;
        } else if (claimed) {
          bind(textExpr, (v) => { const s = v ?? ''; if (parentEl.textContent !== String(s)) parentEl.textContent = s; });
        } else {
          bind(textExpr, (v) => { parentEl.textContent = v ?? ''; });
        }
      } else if (fallbackText !== null && !claimed) {
        parentEl.textContent = fallbackText;
      }
    };
    const bindBoolAttr = (elRef, attrName, propName = attrName) => {
      if (node.namedArgs[attrName] !== undefined) {
        bind(node.namedArgs[attrName], (v) => {
          const yes = Boolean(v);
          if (propName in elRef) elRef[propName] = yes;
          if (yes) elRef.setAttribute(attrName, '');
          else elRef.removeAttribute(attrName);
        });
      }
    };
    let el;
    let children = null;
    let onDispose = null;

    switch (node.tag) {
      case 'Heading': {
        const hm = headingMeta(node);
        const rawLvl = hm.levelExpr !== undefined && hm.levelExpr !== null
          ? safeEval(isDefaultScope ? inst.meta.compile(hm.levelExpr) : compile(hm.levelExpr, vn, localNames), inst.vars, locals, hm.levelExpr)
          : 2;
        const lvl = clampHeadingLevel(rawLvl);
        const c = claim(`h${lvl}`);
        el = c.el;
        if (!c.claimed) el.className = withCls(`f4-heading f4-h${lvl}`);
        bindTextOrChildren(el, c.claimed, hm.textExpr);
        break;
      }
      case 'Text': {
        const c = claim('div');
        el = c.el;
        const clickable = Boolean(node.events.on_click || node.events.on_double_click);
        if (!c.claimed) el.className = withCls(clickable ? 'f4-text f4-clickable' : 'f4-text');
        bindTextOrChildren(el, c.claimed, node.args[0]);
        break;
      }
      case 'Button': {
        const c = claim('button');
        el = c.el;
        if (!c.claimed) {
          el.className = withCls('f4-button');
          el.type = 'button';
        }
        if (node.namedArgs.type !== undefined) {
          bind(node.namedArgs.type, (v) => { el.type = v ? String(v) : 'button'; });
        }
        const textExpr = node.namedArgs.text !== undefined ? node.namedArgs.text : node.args[0];
        const fallback = node.namedArgs.label === undefined && node.namedArgs.title === undefined ? 'Button' : null;
        bindTextOrChildren(el, c.claimed, textExpr, fallback);
        break;
      }
      case 'Link': {
        const c = claim('a');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-link');
        const hrefExpr = node.namedArgs.to !== undefined ? node.namedArgs.to : node.namedArgs.href !== undefined ? node.namedArgs.href : node.args[0];
        const replaceNav = node.namedArgs.replace !== undefined;
        let currentHref = '/';
        if (hrefExpr !== undefined) {
          bind(hrefExpr, (v) => {
            currentHref = v == null ? '/' : String(v) === '' ? '' : safeUrl(v) || (warnUnsafeUrl(v), '#');
            const target = routerMode === 'hash' && currentHref.startsWith('/') ? `#${currentHref}` : currentHref;
            if (el.getAttribute('href') !== target) el.setAttribute('href', target);
            const active = parseUrl(currentHref).path === route.path;
            setAttr(el, 'aria-current', active ? 'page' : null);
          }, true);
        }
        if (node.namedArgs.target !== undefined) {
          bind(node.namedArgs.target, (v) => {
            setAttr(el, 'target', v);
            if (v === '_blank' && node.namedArgs.rel === undefined) el.setAttribute('rel', 'noopener noreferrer');
          });
        }
        if (node.namedArgs.rel !== undefined) bind(node.namedArgs.rel, (v) => setAttr(el, 'rel', v));
        if (node.children.length > 0) {
          children = mountChildrenInto(el, c.claimed);
        } else if (node.args[1] !== undefined) {
          bind(node.args[1], (v) => { const s = v ?? ''; if (el.textContent !== String(s)) el.textContent = s; });
        } else if (hrefExpr !== undefined) {
          bind(hrefExpr, (v) => { const s = v ?? ''; if (el.textContent !== String(s)) el.textContent = s; });
        }
        const clickRunner = node.events.on_click ? makeEventRunner(node.events.on_click, inst, localNames, locals) : null;
        const navClick = (e) => {
          if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return false;
          if (/^https?:\/\//.test(currentHref) || currentHref.startsWith('mailto:') || el.getAttribute('target') === '_blank') return false;
          e.preventDefault();
          applyRoute(currentHref, replaceNav ? 'replace' : 'push');
          if (clickRunner) clickRunner(foarEvent(e, el));
        };
        el[HANDLERS] = { click: navClick };
        break;
      }
      case 'Input': {
        const c = claim('input');
        el = c.el;
        if (!c.claimed) {
          el.className = withCls('f4-input');
          el.type = 'text';
        }
        if (node.namedArgs.type !== undefined) {
          bind(node.namedArgs.type, (v) => { el.type = v ? String(v) : 'text'; });
        } else if (node.namedArgs.secure !== undefined) {
          bind(node.namedArgs.secure, (v) => { el.type = v ? 'password' : 'text'; });
        }
        const valueExpr = node.namedArgs.value !== undefined ? node.namedArgs.value : node.args[0];
        if (valueExpr !== undefined) {
          bind(valueExpr, (v) => {
            const s = v == null ? '' : String(v);
            if (el.value !== s) el.value = s;
          }, true);
        }
        if (node.namedArgs.placeholder !== undefined) {
          bind(node.namedArgs.placeholder, (v) => { el.placeholder = v ?? ''; });
        }
        for (const attr of ['name', 'maxlength', 'minlength', 'pattern', 'autocomplete', 'accept', 'min', 'max', 'step']) {
          if (node.namedArgs[attr] !== undefined) bind(node.namedArgs[attr], (v) => setAttr(el, attr, v == null ? null : String(v)));
        }
        bindBoolAttr(el, 'readonly', 'readOnly');
        bindBoolAttr(el, 'required', 'required');
        bindBoolAttr(el, 'multiple', 'multiple');
        break;
      }
      case 'TextArea': {
        const c = claim('textarea');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-textarea');
        const valueExpr = node.namedArgs.value !== undefined ? node.namedArgs.value : node.args[0];
        if (valueExpr !== undefined) {
          bind(valueExpr, (v) => {
            const s = v == null ? '' : String(v);
            if (el.value !== s) el.value = s;
          }, true);
        }
        if (node.namedArgs.placeholder !== undefined) {
          bind(node.namedArgs.placeholder, (v) => { el.placeholder = v ?? ''; });
        }
        for (const attr of ['name', 'rows', 'cols', 'maxlength']) {
          if (node.namedArgs[attr] !== undefined) bind(node.namedArgs[attr], (v) => setAttr(el, attr, v == null ? null : String(v)));
        }
        bindBoolAttr(el, 'readonly', 'readOnly');
        bindBoolAttr(el, 'required', 'required');
        break;
      }
      case 'Checkbox': {
        const c = claim('input');
        el = c.el;
        if (!c.claimed) {
          el.className = withCls('f4-checkbox');
          el.type = 'checkbox';
        }
        if (node.namedArgs.checked !== undefined) {
          bind(node.namedArgs.checked, (v) => {
            const ch = Boolean(v);
            if (el.checked !== ch) el.checked = ch;
          }, true);
        }
        if (node.namedArgs.indeterminate !== undefined) {
          bind(node.namedArgs.indeterminate, (v) => { el.indeterminate = Boolean(v); }, true);
        }
        if (node.namedArgs.name !== undefined) bind(node.namedArgs.name, (v) => setAttr(el, 'name', v));
        bindBoolAttr(el, 'required', 'required');
        break;
      }
      case 'RichText': {
        const c = claim('div');
        el = c.el;
        if (!c.claimed) {
          el.className = withCls('f4-richtext');
          el.contentEditable = 'true';
          el.setAttribute('role', 'textbox');
          el.setAttribute('aria-multiline', 'true');
          el.spellcheck = true;
        }
        const valueExpr = node.namedArgs.value !== undefined ? node.namedArgs.value : node.args[0];
        if (valueExpr !== undefined) {
          bind(valueExpr, (v) => {
            const s = v == null ? '' : String(v);
            // its own output (on_input) comes back unchanged; anything else is sanitized
            if (el.innerHTML !== s) {
              const clean = sanitizeHtml(s);
              if (el.innerHTML !== clean) el.innerHTML = clean;
            }
          }, true);
        }
        if (node.namedArgs.placeholder !== undefined) {
          bind(node.namedArgs.placeholder, (v) => { el.dataset.placeholder = v ?? ''; });
        }
        if (node.namedArgs.editable !== undefined) {
          bind(node.namedArgs.editable, (v) => {
            el.contentEditable = v ? 'true' : 'false';
            el.setAttribute('aria-readonly', String(!v));
          });
        }
        break;
      }
      case 'Image': {
        const c = claim('img');
        el = c.el;
        if (!c.claimed) {
          el.className = withCls('f4-image');
          el.decoding = 'async';
          el.loading = node.namedArgs.loading !== undefined ? 'eager' : 'lazy';
        }
        if (node.namedArgs.loading !== undefined) {
          bind(node.namedArgs.loading, (v) => {
            const m = String(v ?? 'lazy').toLowerCase();
            el.loading = m === 'eager' ? 'eager' : 'lazy';
          });
        }
        if (node.namedArgs.decoding !== undefined) {
          bind(node.namedArgs.decoding, (v) => {
            const m = String(v ?? 'async').toLowerCase();
            el.decoding = m === 'sync' || m === 'auto' ? m : 'async';
          });
        }
        const srcExpr = node.namedArgs.src !== undefined ? node.namedArgs.src : node.args[0];
        if (srcExpr !== undefined) {
          bind(srcExpr, (raw) => {
            const v = raw ? safeUrl(raw, true) || (warnUnsafeUrl(raw), '') : '';
            if (v) {
              el.src = v;
              el.hidden = false;
            } else {
              el.removeAttribute('src');
              el.hidden = true;
            }
          });
        }
        if (node.namedArgs.alt !== undefined) bind(node.namedArgs.alt, (v) => { el.alt = v ?? ''; });
        for (const [n, a] of [['width', 'width'], ['height', 'height'], ['referrer_policy', 'referrerpolicy'], ['crossorigin', 'crossorigin']]) {
          if (node.namedArgs[n] !== undefined) bind(node.namedArgs[n], (v) => setAttr(el, a, v == null ? null : String(v)));
        }
        break;
      }
      case 'Spinner': {
        const c = claim('div');
        el = c.el;
        let txt;
        if (!c.claimed) {
          el.className = withCls('f4-spinner-wrap');
          // WCAG 4.1.3: "Loading…" is a status message
          el.setAttribute('role', 'status');
          const ring = doc.createElement('div');
          ring.setAttribute('aria-hidden', 'true');
          ring.className = 'f4-spinner-ring';
          txt = doc.createElement('span');
          el.append(ring, txt);
        } else {
          txt = el.querySelector('span') || el.appendChild(doc.createElement('span'));
        }
        if (node.args[0]) bind(node.args[0], (v) => { txt.textContent = v ?? ''; });
        else if (!c.claimed) txt.textContent = 'Loading...';
        break;
      }
      case 'Host': {
        const c = claim('div');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-host');
        if (node.children.length > 0) children = mountChildrenInto(el, c.claimed);
        break;
      }
      case 'Video':
      case 'Audio': {
        const isVideo = node.tag === 'Video';
        const c = claim(isVideo ? 'video' : 'audio');
        el = c.el;
        if (!c.claimed) el.className = withCls(isVideo ? 'f4-video' : 'f4-audio');
        const srcExpr = node.namedArgs.src !== undefined ? node.namedArgs.src : node.args[0];
        if (srcExpr !== undefined) bind(srcExpr, (v) => setAttr(el, 'src', safeUrl(v, true)));
        if (node.namedArgs.src_object !== undefined) {
          bind(node.namedArgs.src_object, (v) => { el.srcObject = v ?? null; });
        }
        if (isVideo && node.namedArgs.poster !== undefined) bind(node.namedArgs.poster, (v) => setAttr(el, 'poster', safeUrl(v, true)));
        if (node.namedArgs.preload !== undefined) bind(node.namedArgs.preload, (v) => setAttr(el, 'preload', v));
        if (isVideo) {
          for (const d of ['width', 'height']) {
            if (node.namedArgs[d] !== undefined) bind(node.namedArgs[d], (v) => setAttr(el, d, v == null ? null : String(v)));
          }
        }
        for (const name of isVideo ? ['controls', 'autoplay', 'loop', 'muted', 'playsinline'] : ['controls', 'autoplay', 'loop', 'muted']) {
          if (node.namedArgs[name] !== undefined) bind(node.namedArgs[name], (v) => {
            const yes = Boolean(v);
            const prop = name === 'playsinline' ? 'playsInline' : name;
            el[prop] = yes;
            if (yes) el.setAttribute(name, ''); else el.removeAttribute(name);
          });
        }
        break;
      }
      case 'Iframe': {
        const c = claim('iframe');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-iframe');
        const srcExpr = node.namedArgs.src !== undefined ? node.namedArgs.src : node.args[0];
        if (srcExpr !== undefined) bind(srcExpr, (v) => setAttr(el, 'src', safeUrl(v)));
        for (const attr of ['srcdoc', 'sandbox', 'allow', 'loading', 'width', 'height']) {
          if (node.namedArgs[attr] !== undefined) bind(node.namedArgs[attr], (v) => setAttr(el, attr, v == null ? null : String(v)));
        }
        break;
      }
      case 'Canvas': {
        const c = claim('canvas');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-canvas');
        for (const name of ['width', 'height']) {
          if (node.namedArgs[name] !== undefined) bind(node.namedArgs[name], (v) => {
            const n = Number(v);
            if (Number.isFinite(n)) {
              if (el[name] !== n) el[name] = n;
              el.setAttribute(name, String(n));
            }
          });
        }
        break;
      }
      case 'Svg': {
        const c = claim('svg', SVG_NS);
        el = c.el;
        if (!c.claimed) {
          el.setAttribute('class', withCls('f4-svg'));
          el.setAttribute('xmlns', SVG_NS);
        }
        for (const [name, attr] of [['view_box', 'viewBox'], ['width', 'width'], ['height', 'height'], ['preserve_aspect_ratio', 'preserveAspectRatio'], ['fill', 'fill'], ['stroke', 'stroke'], ['stroke_width', 'stroke-width']]) {
          if (node.namedArgs[name] !== undefined) bind(node.namedArgs[name], (v) => setAttr(el, attr, v == null ? null : String(v)));
        }
        if (node.children.length > 0) children = mountChildrenInto(el, c.claimed);
        break;
      }
      case 'Dialog': {
        const c = claim('dialog');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-dialog');
        children = mountChildrenInto(el, c.claimed);
        const dialog = el;
        let wantOpen = node.namedArgs.open === undefined;
        let opener = null;
        const restoreOpener = () => {
          const prev = opener;
          opener = null;
          if (prev && prev.isConnected && typeof prev.focus === 'function') {
            const ae = doc.activeElement;
            if (!ae || ae === doc.body || dialog.contains(ae)) {
              queueMicrotask(() => { if (prev.isConnected) prev.focus(); });
            }
          }
        };
        const sync = () => {
          if (wantOpen) {
            if (!dialog.isConnected) return queueMicrotask(sync); // not in the page yet
            if (dialog.open && dialog.matches && !dialog.matches(':modal')) dialog.close(); // server-rendered open
            if (!dialog.open) {
              const ae = doc.activeElement;
              if (ae && ae !== doc.body && !dialog.contains(ae)) opener = ae;
              if (typeof dialog.showModal === 'function') dialog.showModal();
              else dialog.setAttribute('open', '');
            }
          } else if (dialog.open || dialog.hasAttribute('open')) {
            if (typeof dialog.close === 'function') dialog.close();
            else dialog.removeAttribute('open');
            restoreOpener();
          }
        };
        if (node.namedArgs.open !== undefined) bind(node.namedArgs.open, (v) => { wantOpen = Boolean(v); sync(); });
        else sync();
        const closeRunner = node.events.on_close ? makeEventRunner(node.events.on_close, inst, localNames, locals) : null;
        dialog.addEventListener('cancel', (e) => {
          e.preventDefault();
          if (closeRunner) closeRunner();
        });
        dialog.addEventListener('click', (e) => {
          if (e.target !== dialog || !closeRunner || e.detail === 0) return;
          const r = dialog.getBoundingClientRect?.();
          if (r && (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom)) {
            closeRunner();
          }
        });
        onDispose = () => {
          if (dialog.open || dialog.hasAttribute('open')) {
            if (typeof dialog.close === 'function') dialog.close();
            else dialog.removeAttribute('open');
            restoreOpener();
          }
        };
        break;
      }
      case 'Form': {
        const c = claim('form');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-form');
        for (const attr of ['action', 'method']) {
          if (node.namedArgs[attr] !== undefined) bind(node.namedArgs[attr], (v) => setAttr(el, attr, attr === 'action' ? safeUrl(v) : v));
        }
        bindBoolAttr(el, 'novalidate', 'noValidate');
        children = mountChildrenInto(el, c.claimed);
        break;
      }
      case 'Select': {
        const c = claim('select');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-select');
        if (node.namedArgs.name !== undefined) bind(node.namedArgs.name, (v) => setAttr(el, 'name', v));
        bindBoolAttr(el, 'multiple', 'multiple');
        bindBoolAttr(el, 'required', 'required');
        children = mountChildrenInto(el, c.claimed);
        const valueExpr = node.namedArgs.value !== undefined ? node.namedArgs.value : node.args[0];
        if (valueExpr !== undefined) {
          bind(valueExpr, (v) => {
            const s = v == null ? '' : String(v);
            if (el.value !== s) el.value = s;
          }, true);
        }
        break;
      }
      case 'Option': {
        const c = claim('option');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-option');
        const valExpr = node.namedArgs.value !== undefined ? node.namedArgs.value : node.args[0];
        const lblExpr = node.namedArgs.value !== undefined ? (node.args[0] ?? valExpr) : (node.args[1] ?? node.args[0]);
        if (valExpr !== undefined) bind(valExpr, (v) => { el.value = v == null ? '' : String(v); });
        if (node.namedArgs.selected !== undefined) bind(node.namedArgs.selected, (v) => { el.selected = Boolean(v); });
        bindTextOrChildren(el, c.claimed, lblExpr);
        break;
      }
      case 'Slider': {
        const c = claim('input');
        el = c.el;
        if (!c.claimed) {
          el.className = withCls('f4-slider');
          el.type = 'range';
        }
        if (node.namedArgs.min !== undefined) bind(node.namedArgs.min, (v) => setAttr(el, 'min', v == null ? null : String(v)));
        if (node.namedArgs.max !== undefined) bind(node.namedArgs.max, (v) => setAttr(el, 'max', v == null ? null : String(v)));
        if (node.namedArgs.step !== undefined) bind(node.namedArgs.step, (v) => setAttr(el, 'step', v == null ? null : String(v)));
        if (node.namedArgs.name !== undefined) bind(node.namedArgs.name, (v) => setAttr(el, 'name', v));
        const valueExpr = node.namedArgs.value !== undefined ? node.namedArgs.value : node.args[0];
        if (valueExpr !== undefined) {
          bind(valueExpr, (v) => {
            const s = v == null ? '0' : String(v);
            if (el.value !== s) el.value = s;
          }, true);
        }
        break;
      }
      case 'Progress': {
        const c = claim('progress');
        el = c.el;
        if (!c.claimed) el.className = withCls('f4-progress');
        if (node.namedArgs.max !== undefined) bind(node.namedArgs.max, (v) => setAttr(el, 'max', v == null ? null : String(v)));
        const valueExpr = node.namedArgs.value !== undefined ? node.namedArgs.value : node.args[0];
        if (valueExpr !== undefined) bind(valueExpr, (v) => { el.value = Number(v ?? 0); });
        break;
      }
      case 'Row':
      case 'Column': {
        const c = claim('div');
        el = c.el;
        if (!c.claimed) el.className = withCls(node.tag === 'Row' ? 'f4-row' : 'f4-column');
        children = mountChildrenInto(el, c.claimed);
        break;
      }
      case 'El': {
        const rawTag = node.namedArgs.tag !== undefined
          ? String(safeEval(compile(node.namedArgs.tag, vn, localNames), inst.vars, locals, node.namedArgs.tag) || 'div')
          : 'div';
        const safeTag = /^[a-z][a-z0-9-]*$/i.test(rawTag) ? rawTag.toLowerCase() : 'div';
        const c = claim(safeTag);
        el = c.el;
        if (!c.claimed && scCls) el.className = scCls;
        bindTextOrChildren(el, c.claimed, node.args[0]);
        break;
      }
      default: {
        if (SEMANTIC_LEAF_TAGS[node.tag]) {
          const [htmlTag, baseCls] = SEMANTIC_LEAF_TAGS[node.tag];
          const c = claim(htmlTag);
          el = c.el;
          if (!c.claimed) el.className = withCls(baseCls);
          if (node.tag === 'Label') {
            const fExpr = node.namedArgs.for !== undefined ? node.namedArgs.for : node.namedArgs.html_for;
            if (fExpr !== undefined) bind(fExpr, (v) => setAttr(el, 'for', v));
          } else if (node.tag === 'Th' || node.tag === 'Td') {
            for (const attr of ['colspan', 'rowspan', 'scope']) {
              if (node.namedArgs[attr] !== undefined) bind(node.namedArgs[attr], (v) => setAttr(el, attr, v == null ? null : String(v)));
            }
          }
          bindTextOrChildren(el, c.claimed, node.args[0]);
        } else if (SEMANTIC_BOX_TAGS[node.tag]) {
          const [htmlTag, baseCls] = SEMANTIC_BOX_TAGS[node.tag];
          const c = claim(htmlTag);
          el = c.el;
          if (!c.claimed) el.className = withCls(baseCls);
          if (node.tag === 'Details' && node.namedArgs.open !== undefined) {
            bind(node.namedArgs.open, (v) => { el.open = Boolean(v); });
          }
          children = mountChildrenInto(el, c.claimed);
        } else if (SVG_CHILD_TAGS[node.tag]) {
          const svgTag = SVG_CHILD_TAGS[node.tag];
          const c = claim(svgTag, SVG_NS);
          el = c.el;
          if (!c.claimed && scCls) el.setAttribute('class', scCls);
          for (const k in node.namedArgs) {
            const attr = SVG_ATTR_MAP[k];
            if (attr) bind(node.namedArgs[k], (v) => setAttr(el, attr, v == null ? null : String(v)));
          }
          if (node.tag === 'SvgText') bindTextOrChildren(el, c.claimed, node.args[0]);
          else if (node.children.length > 0) children = mountChildrenInto(el, c.claimed);
        } else {
          const c = claim('div');
          el = c.el;
          if (!c.claimed) el.textContent = `[Unknown element: ${node.tag}]`;
        }
      }
    }

    if (hydrating && scCls) addClasses(el, scCls);
    let flushStyle = null;
    if (sc.dynamic.length === 1) {
      const d = sc.dynamic[0];
      bind(d.expr, (v) => {
        const css = inlineStyleToCss(d.key, v);
        if (css) el.setAttribute('style', css);
        else el.removeAttribute('style');
      });
    } else if (sc.dynamic.length > 1) {
      const parts = new Array(sc.dynamic.length).fill('');
      let styleDirty = false;
      for (let i = 0; i < sc.dynamic.length; i++) {
        const d = sc.dynamic[i];
        const idx = i;
        bind(d.expr, (v) => {
          parts[idx] = inlineStyleToCss(d.key, v);
          styleDirty = true;
        });
      }
      flushStyle = () => {
        if (!styleDirty) return;
        styleDirty = false;
        let css = '';
        for (let i = 0; i < parts.length; i++) {
          if (parts[i]) css = css ? `${css};${parts[i]}` : parts[i];
        }
        if (css) el.setAttribute('style', css);
        else el.removeAttribute('style');
      };
    }
    const na = node.namedArgs;
    if (plan.hasCommonAttrs) {
      if (na.title !== undefined && node.tag !== 'Image') {
        // An icon button's tooltip is also its accessible name (unless `label:` says
        // otherwise). A button with readable text keeps that text as its name, and
        // the title stays a tooltip: WCAG 2.5.3, the name contains the visible label.
        const nameFromTitle = node.tag === 'Button' && na.label === undefined;
        bind(na.title, (v) => {
          if (v) el.title = v;
          else el.removeAttribute('title');
          if (nameFromTitle) setAttr(el, 'aria-label', /[\p{L}\p{N}]/u.test(el.textContent || '') ? null : v);
        });
      }
      if (na.label !== undefined) bind(na.label, (v) => setAttr(el, 'aria-label', v));
      if (na.role !== undefined) bind(na.role, (v) => setAttr(el, 'role', v));
      if (na.tab_index !== undefined) bind(na.tab_index, (v) => setAttr(el, 'tabindex', v == null ? v : String(v)));
      if (na.id !== undefined) bind(na.id, (v) => setAttr(el, 'id', v));
      if (na.disabled !== undefined) {
        bind(na.disabled, (v) => {
          const dis = Boolean(v);
          if ('disabled' in el) el.disabled = dis;
          setAttr(el, 'aria-disabled', dis ? 'true' : null);
        });
      }
      if (na.class !== undefined) {
        let prevExtra = [];
        bind(na.class, (v) => {
          for (const cls of prevExtra) el.classList.remove(cls);
          prevExtra = v ? String(v).split(/\s+/).filter(Boolean) : [];
          for (const cls of prevExtra) el.classList.add(cls);
        });
      }
      if (na.aria !== undefined) {
        let prev = [];
        bind(na.aria, (obj) => {
          const keys = obj ? Object.keys(obj) : [];
          for (const k of prev) if (!keys.includes(k)) removeAttr(el, prefixedAttr('aria', k));
          for (const k of keys) setAttr(el, prefixedAttr('aria', k), obj[k]);
          prev = keys;
        });
      }
      if (na.data !== undefined) {
        let prev = [];
        bind(na.data, (obj) => {
          const keys = obj && typeof obj === 'object' ? Object.keys(obj) : [];
          for (const k of prev) if (!keys.includes(k)) removeAttr(el, prefixedAttr('data', k));
          for (const k of keys) setDataAttr(el, prefixedAttr('data', k), obj[k]);
          prev = keys;
        });
      }
      if (na.attrs !== undefined) {
        let prev = [];
        bind(na.attrs, (obj) => {
          const keys = obj && typeof obj === 'object' ? Object.keys(obj) : [];
          for (const k of prev) if (!keys.includes(k)) removeAttr(el, k);
          for (const k of keys) {
            const name = String(k).toLowerCase();
            if (!/^[a-z][a-z0-9:_-]*$/.test(name) || name.startsWith('on')) continue;
            let val = obj[k];
            if (name === 'href' || name === 'src') val = safeUrl(val, name === 'src');
            if (val === undefined || val === null || val === false) el.removeAttribute(name);
            else el.setAttribute(name, val === true ? '' : String(val));
          }
          prev = keys;
        });
      }
      if (plan.dataAttrs) {
        for (let i = 0; i < plan.dataAttrs.length; i++) {
          const [attrName, argExpr] = plan.dataAttrs[i];
          bind(argExpr, (v) => setDataAttr(el, attrName, v));
        }
      }
      if (na.drag !== undefined) {
        const dragFn = compile(na.drag, vn, localNames);
        const textFn = na.drag_text !== undefined ? compile(na.drag_text, vn, localNames) : null;
        el.setAttribute('draggable', 'true');
        dragSources.set(el, () => ({
          payload: safeEval(dragFn, inst.vars, locals, na.drag),
          text: textFn ? safeEval(textFn, inst.vars, locals, na.drag_text) : '',
        }));
      }
    }
    // Element `#ref_name` / `ref:` registration
    const refName = node.refName || null;
    if (refName) {
      refs.set(refName, el);
      if (el.dataset) el.dataset.f4Ref = refName;
    }
    // `.morph(id)` shared-element FLIP identity
    if (node.morphId !== undefined && node.morphId !== null) {
      bind(node.morphId, (v) => {
        if (v == null || v === '') delete el.dataset.f4Morph;
        else el.dataset.f4Morph = String(v);
      });
    }
    let hostName = null;
    let hostProps = undefined;
    let hostMounted = false;
    const shallowEq = (a, b) => {
      if (Object.is(a, b)) return true;
      if (!a || !b || typeof a !== 'object' || typeof b !== 'object') return false;
      const ka = Object.keys(a), kb = Object.keys(b);
      if (ka.length !== kb.length) return false;
      for (let i = 0; i < ka.length; i++) if (!Object.is(a[ka[i]], b[ka[i]])) return false;
      return true;
    };
    if (node.tag === 'Host') {
      const hostExpr = na.name !== undefined ? na.name : na.ref !== undefined ? na.ref : na.id;
      const propsExpr = na.props;
      if (propsExpr !== undefined) {
        bind(propsExpr, (v) => {
          const same = hostMounted && shallowEq(hostProps, v);
          hostProps = v;
          if (hostMounted && hostName && !same) {
            callbacks.onUpdate?.(el, { instanceKey: inst.key, viewName: inst.viewName, path, name: hostName, props: hostProps });
          }
        });
      }
      if (hostExpr !== undefined) {
        bind(hostExpr, (v) => {
          const next = v == null || v === '' ? null : String(v);
          if (hostName === next) return;
          const info = { instanceKey: inst.key, viewName: inst.viewName, path, props: hostProps };
          clearHost(hostName, el, info);
          hostName = next;
          setHost(hostName, el, info);
          hostMounted = Boolean(hostName);
        });
      }
    }
    if (plan.hasEvents) registerEvents(el, node, inst, localNames, locals);
    if (bindings.length > 0) {
      runBindings(bindings, inst.vars, locals);
      if (flushStyle) flushStyle();
    }
    if (plan.hasAutofocus) {
      const af = compile(na.autofocus, vn, localNames);
      if (safeEval(af, inst.vars, locals, na.autofocus)) {
        el.autofocus = true;
        el.setAttribute('autofocus', '');
        queueMicrotask(() => {
          if (!el.isConnected) return;
          el.focus();
          if (node.tag === 'Input' && el.value) el.select(); // rename-style: select existing text
        });
      }
    }
    if (!hydrating && na.enter !== undefined) {
      const enterFn = isDefaultScope ? inst.meta.compile(na.enter) : compile(na.enter, vn, localNames);
      const spec = safeEval(enterFn, inst.vars, locals, na.enter);
      if (spec) queueMicrotask(() => { if (el.isConnected) runEnterMotion(el, spec); });
    }
    const exitSpecFn = na.exit !== undefined
      ? (isDefaultScope ? inst.meta.compile(na.exit) : compile(na.exit, vn, localNames))
      : null;

    if (!children && bindings.length === 0 && node.tag !== 'Host' && !onDispose && !exitSpecFn && !refName) {
      return { el, deps: EMPTY_SET, update: NOOP, dispose: NOOP };
    }

    let ownDeps = nodeOwnDepsCache.get(node);
    if (!ownDeps) {
      ownDeps = bindings.length === 0
        ? EMPTY_SET
        : bindings.length === 1
          ? exprDeps(bindings[0].expr)
          : mergeDeps(...bindings.map((b) => exprDeps(b.expr)));
      if (node.tag === 'Link') ownDeps = mergeDeps(ownDeps, ROUTE_SET);
      nodeOwnDepsCache.set(node, ownDeps);
    }
    const deps = !children || children.length === 0
      ? ownDeps
      : mergeDeps(ownDeps, blockDeps(children));

    return {
      el,
      deps,
      update(changes) {
        if (changes && !needsUpdate(deps, changes)) return;
        if (!changes || needsUpdate(ownDeps, changes)) {
          runBindings(bindings, inst.vars, locals);
          if (flushStyle) flushStyle();
        }
        if (children) for (const c of children) c.update(changes);
      },
      dispose() {
        if (exitSpecFn) runExitMotion(el, safeEval(exitSpecFn, inst.vars, locals, na.exit));
        if (onDispose) onDispose();
        if (refName && refs.get(refName) === el) refs.delete(refName);
        if (children) for (const c of children) c.dispose();
        if (node.tag === 'Host') clearHost(hostName, el, { instanceKey: inst.key, viewName: inst.viewName, path, props: hostProps });
      },
    };
  }

  function mountSubView(node, inst, localNames, locals, path) {
    const childDecl = viewMap.get(node.tag);
    const vn = inst.meta.varNames;
    let propFns;
    let hostAttrFns;
    let subViewDeps;
    const cached = subViewPropCache.get(node);
    const localKey = localNames.join(',');
    if (cached && cached.localKey === localKey) {
      propFns = cached.propFns;
      hostAttrFns = cached.hostAttrFns;
      subViewDeps = cached.subViewDeps;
    } else {
      propFns = [];
      hostAttrFns = [];
      const paramSet = new Set(childDecl.params.map((p) => p.name));
      node.args.forEach((expr, i) => {
        const p = childDecl.params[i];
        if (p) propFns.push({ name: p.name, fn: compile(expr, vn, localNames), expr, deps: exprDeps(expr) });
      });
      for (const [name, expr] of Object.entries(node.namedArgs)) {
        if (name === 'slot') continue;
        if (!paramSet.has(name) && (name === 'data' || name.startsWith('data_'))) {
          hostAttrFns.push({ name, fn: compile(expr, vn, localNames), expr, deps: exprDeps(expr) });
          continue;
        }
        propFns.push({ name, fn: compile(expr, vn, localNames), expr, deps: exprDeps(expr) });
      }
      subViewDeps = node.children && node.children.length
        ? STAR_SET
        : mergeDeps(...propFns.map((p) => p.deps), ...hostAttrFns.map((h) => h.deps));
      subViewPropCache.set(node, { localKey, propFns, hostAttrFns, subViewDeps });
    }
    const props = {};
    for (let i = 0; i < propFns.length; i++) {
      const p = propFns[i];
      props[p.name] = safeEval(p.fn, inst.vars, locals, p.expr);
    }

    const emitter = (event, payload) => {
      const spec = node.events[`on_${event}`];
      if (spec) makeEventRunner(spec, inst, localNames, locals)(payload);
    };
    const slotCtx = node.children && node.children.length
      ? { nodes: node.children, inst, localNames, locals, path }
      : null;
    const child = createInstance(`${inst.key}/${path}`, childDecl, props, emitter, inst, slotCtx);
    const mounted = mountInstance(child, false, hostAttrFns.length > 0);
    const isRange = Boolean(child.isWrapperless);
    const el = isRange ? mounted.start : mounted;
    let prevHostDataKeys = [];
    const applyHostAttrs = (changes) => {
      if (isRange) return;
      for (let i = 0; i < hostAttrFns.length; i++) {
        const h = hostAttrFns[i];
        if (changes && !needsUpdate(h.deps, changes)) continue;
        const v = safeEval(h.fn, inst.vars, locals, h.expr);
        if (h.name === 'data') {
          const keys = v && typeof v === 'object' ? Object.keys(v) : [];
          for (const k of prevHostDataKeys) if (!keys.includes(k)) removeAttr(el, prefixedAttr('data', k));
          for (const k of keys) setDataAttr(el, prefixedAttr('data', k), v[k]);
          prevHostDataKeys = keys;
        } else {
          setDataAttr(el, prefixedAttr('data', h.name.slice(5)), v);
        }
      }
    };
    if (hostAttrFns.length) applyHostAttrs(null);

    const block = isRange
      ? { isRange: true, start: mounted.start, end: mounted.end, _frag: mounted._frag, get blocks() { return child.blocks; }, el }
      : { el };
    block.propDeps = subViewDeps;
    block.update = (changes) => {
      if (hostAttrFns.length) applyHostAttrs(changes);
      const forceObjectProps = Boolean(changes && (changes === STAR_SET || changes.has('*')));
      for (let i = 0; i < propFns.length; i++) {
        const p = propFns[i];
        if (changes && !needsUpdate(p.deps, changes)) continue;
        const v = propValue(child.meta, p.name, safeEval(p.fn, inst.vars, locals, p.expr));
        if (v !== child.vars[p.name] || (forceObjectProps && v !== null && typeof v === 'object')) {
          child.vars[p.name] = v;
          markDirty(child, p.name);
        }
      }
      if (
        child.meta.impure ||
        child.subtreeDirty ||
        child.dirtyVars ||
        child.mountedState !== child.state ||
        (pendingGlobalForFlush && pendingGlobalForFlush.size > 0) ||
        child.slotCtx
      ) {
        updateInstance(child, pendingGlobalForFlush);
      }
    };
    block.dispose = () => disposeInstance(child);
    return block;
  }

  function childSlotName(ch, slotInst, slotLocalNames, slotLocals) {
    const expr = ch.namedArgs && ch.namedArgs.slot;
    if (expr === undefined) return 'default';
    const fn = compile(expr, slotInst.meta.varNames, slotLocalNames);
    const v = safeEval(fn, slotInst.vars, slotLocals, expr);
    return v == null || v === '' ? 'default' : String(v);
  }

  // Slot() / Slot(name: "header") { fallback }: wrapperless by default (or legacy .f4-slot if styled in css {})
  function mountSlot(node, inst, localNames, locals, path) {
    const wrapped = Boolean(legacyWrappers.slot && !inRestrictedParent);
    let el = null;
    let claimed = false;
    let range = null;
    if (wrapped) {
      const c = claim('div');
      el = c.el;
      claimed = c.claimed;
      if (!claimed) {
        el.className = 'f4-slot';
        el.style.display = 'contents';
      }
      enterHydrate(el, claimed);
    } else {
      range = createRange('slot');
    }
    const nameExpr = node.namedArgs.name !== undefined ? node.namedArgs.name : node.args[0];
    const wanted = nameExpr !== undefined
      ? String(safeEval(compile(nameExpr, inst.meta.varNames, localNames), inst.vars, locals, nameExpr) ?? 'default')
      : 'default';
    let blocks = [];
    const ctx = inst.slotCtx;
    const projected = ctx
      ? ctx.nodes.filter((ch) => childSlotName(ch, ctx.inst, ctx.localNames, ctx.locals) === wanted)
      : [];
    if (projected.length > 0) {
      blocks = projected.map((ch, i) => mountNode(ch, ctx.inst, ctx.localNames, ctx.locals, `${ctx.path}/slot-${wanted}/${i}`));
    } else if (node.children && node.children.length > 0) {
      blocks = node.children.map((ch, i) => mountNode(ch, inst, localNames, locals, `${path}/fallback/${i}`));
    }
    if (wrapped) {
      for (const b of blocks) appendBlock(el, b);
      leaveHydrate();
      return {
        el,
        update() { for (const b of blocks) b.update(); },
        dispose() { for (const b of blocks) b.dispose(); blocks = []; },
      };
    }
    if (!hydrating) {
      for (const b of blocks) insertBlockBefore(range._frag, b, range.end);
    }
    range.blocks = blocks;
    return {
      isRange: true,
      start: range.start,
      end: range.end,
      _frag: range._frag,
      el: range.start,
      get blocks() { return blocks; },
      update() {
        for (const b of blocks) b.update();
      },
      dispose() {
        for (const b of blocks) b.dispose();
        blocks = [];
      },
    };
  }

  // Portal(target: "#modal-root") { ... }: reactive target switching + zero anchor <div>!
  function mountPortal(node, inst, localNames, locals, path) {
    // During hydration, discard any server-rendered `.f4-portal` placeholder inside container
    if (hydrating && hyCursor && hyCursor.classList?.contains('f4-portal')) {
      const ssrPortal = hyCursor;
      hyCursor = ssrPortal.nextElementSibling;
      ssrPortal.remove();
    }
    const anchor = doc.createComment('f4-portal');
    const targetExpr = node.namedArgs.target !== undefined ? node.namedArgs.target : node.args[0];
    const targetFn = targetExpr !== undefined ? compile(targetExpr, inst.meta.varNames, localNames) : null;
    const resolveTarget = () => {
      const selector = targetFn ? safeEval(targetFn, inst.vars, locals, targetExpr) : 'body';
      const el = (selector && selector !== 'body' ? doc.querySelector(String(selector)) : null) || doc.body || container;
      return { selector: String(selector || 'body'), el };
    };
    let curTarget = resolveTarget();
    const portalRoot = doc.createElement('div');
    portalRoot.className = 'f4-portal-root';
    portalRoot.dataset.portalTarget = curTarget.selector;
    curTarget.el.appendChild(portalRoot);

    listen(portalRoot);

    // Portals live outside `container`, so mount their children fresh (not claiming inside container).
    const wasHydrating = hydrating;
    hydrating = false;
    const blocks = node.children.map((ch, i) => mountNode(ch, inst, localNames, locals, `${path}/portal/${i}`));
    for (const b of blocks) appendBlock(portalRoot, b);
    hydrating = wasHydrating;

    return {
      el: anchor,
      update(changes) {
        if (targetFn) {
          const nextTarget = resolveTarget();
          if (nextTarget.el !== curTarget.el) {
            curTarget = nextTarget;
            portalRoot.dataset.portalTarget = curTarget.selector;
            curTarget.el.appendChild(portalRoot);
          }
        }
        for (const b of blocks) b.update(changes);
      },
      dispose() {
        for (const b of blocks) b.dispose();
        unlisten(portalRoot);
        portalRoot.remove();
      },
    };
  }

  // Catch { ... } Fallback { err => ... }: wrapperless by default (or legacy .f4-catch if styled in css {})
  function mountCatch(node, inst, localNames, locals, path) {
    const wrapped = Boolean(legacyWrappers.catch && !inRestrictedParent);
    let el = null;
    let claimed = false;
    let range = null;
    if (wrapped) {
      const c = claim('div');
      el = c.el;
      claimed = c.claimed;
      if (!claimed) {
        el.className = 'f4-catch';
        el.style.display = 'contents';
      }
    } else {
      range = createRange('catch');
    }
    let failed = false;
    let blocks = [];
    let fallbackLocals = null;
    const fbNames = node.fallbackBinding ? dedupe([...localNames, node.fallbackBinding]) : localNames;

    function clearBlocks() {
      for (const b of blocks) {
        b.dispose();
        removeBlock(b);
      }
      if (wrapped) el.textContent = '';
      blocks = [];
    }

    function showFallback(err) {
      clearBlocks();
      failed = true;
      const errObj = { message: err?.message || String(err), view: inst.viewName };
      callbacks.onError?.(errObj, err);
      if (!node.elseChildren || !node.elseChildren.length) return;
      fallbackLocals = Object.create(locals || null);
      if (node.fallbackBinding) fallbackLocals[node.fallbackBinding] = errObj;
      const wasHy = hydrating;
      hydrating = false;
      blocks = node.elseChildren.map((ch, i) => mountNode(ch, inst, fbNames, fallbackLocals, `${path}/fallback/${i}`));
      hydrating = wasHy;
      if (wrapped) {
        for (const b of blocks) appendBlock(el, b);
      } else {
        const parent = range.end.parentNode || range._frag;
        for (const b of blocks) insertBlockBefore(parent, b, range.end);
      }
    }

    const wrapResult = (onUpdate) => wrapped
      ? { el, update: onUpdate, dispose() { for (const b of blocks) b.dispose(); blocks = []; } }
      : {
          isRange: true,
          start: range.start,
          end: range.end,
          _frag: range._frag,
          el: range.start,
          get blocks() { return blocks; },
          update: onUpdate,
          dispose() { for (const b of blocks) b.dispose(); blocks = []; },
        };

    catchDepth++;
    if (wrapped) enterHydrate(el, claimed);
    try {
      blocks = node.children.map((ch, i) => mountNode(ch, inst, localNames, locals, `${path}/try/${i}`));
      if (wrapped) {
        for (const b of blocks) appendBlock(el, b);
        leaveHydrate();
      } else if (!hydrating) {
        for (const b of blocks) insertBlockBefore(range._frag, b, range.end);
      }
    } catch (err) {
      if (wrapped) leaveHydrate();
      catchDepth--;
      showFallback(err);
      return wrapResult((changes) => { for (const b of blocks) b.update(changes); });
    }
    catchDepth--;

    return wrapResult((changes) => {
      if (failed) {
        for (const b of blocks) b.update(changes);
        return;
      }
      catchDepth++;
      try {
        for (const b of blocks) b.update(changes);
      } catch (err) {
        catchDepth--;
        showFallback(err);
        return;
      }
      catchDepth--;
    });
  }

  function itemKey(item, index) {
    if (item !== null && typeof item === 'object') {
      if (item.id !== undefined) return `i:${item.id}`;
      if (item.key !== undefined) return `k:${item.key}`;
      return `n:${index}`;
    }
    if (typeof item === 'string' || typeof item === 'number') return `v:${item}`;
    return `n:${index}`;
  }

  // If(cond) { … } Else { … }: wrapperless by default (or legacy .f4-if if styled in css {})
  function mountIf(node, inst, localNames, locals, path) {
    const wrapped = Boolean(legacyWrappers.if && !inRestrictedParent);
    let el = null;
    let claimed = false;
    let range = null;
    if (wrapped) {
      const c = claim('div');
      el = c.el;
      claimed = c.claimed;
      if (!claimed) {
        el.className = 'f4-if';
        el.style.display = 'contents';
      }
    } else {
      range = createRange('if');
    }
    const expr = node.args[0] !== undefined ? node.args[0] : 'false';
    const fn = compile(expr, inst.meta.varNames, localNames);
    const branches = [node.children, node.elseChildren || null];
    let shown = -1;
    let blocks = null;
    function update(first = false, changes = null) {
      const want = safeEval(fn, inst.vars, locals, expr) ? 0 : branches[1] ? 1 : -1;
      if (want === shown) {
        if (blocks) for (const b of blocks) b.update(changes);
        return;
      }
      if (blocks) {
        for (const b of blocks) {
          b.dispose();
          removeBlock(b);
        }
        if (wrapped) el.textContent = '';
        blocks = null;
      }
      shown = want;
      if (want >= 0) {
        if (wrapped && first && claimed) enterHydrate(el, true);
        blocks = branches[want].map((ch, i) => mountNode(ch, inst, localNames, locals, `${path}/${want ? 'else' : 'if'}${i}`));
        if (wrapped) {
          for (const b of blocks) appendBlock(el, b);
          if (first && claimed) leaveHydrate();
        } else if (!(first && hydrating)) {
          const parent = range.end.parentNode || range._frag;
          for (const b of blocks) insertBlockBefore(parent, b, range.end);
        }
      }
    }
    update(true, null);
    if (wrapped) {
      return {
        el,
        update: (changes) => update(false, changes),
        dispose() { if (blocks) for (const b of blocks) b.dispose(); blocks = null; },
      };
    }
    return {
      isRange: true,
      start: range.start,
      end: range.end,
      _frag: range._frag,
      el: range.start,
      get blocks() { return blocks || EMPTY_ARRAY; },
      update: (changes) => update(false, changes),
      dispose() {
        if (blocks) for (const b of blocks) b.dispose();
        blocks = null;
      },
    };
  }

  // Match(value) { pattern => … }: wrapperless by default (or legacy .f4-match if styled in css {})
  function mountMatch(node, inst, localNames, locals, path) {
    const wrapped = Boolean(legacyWrappers.match && !inRestrictedParent);
    let el = null;
    let claimed = false;
    let range = null;
    if (wrapped) {
      const c = claim('div');
      el = c.el;
      claimed = c.claimed;
      if (!claimed) {
        el.className = 'f4-match';
        el.style.display = 'contents';
      }
    } else {
      range = createRange('match');
    }
    const expr = node.args[0];
    const fn = compile(expr, inst.meta.varNames, localNames);
    const arms = node.arms.map((a, i) => {
      const names = a.binding ? [...localNames, '__m', a.binding] : [...localNames, '__m'];
      return { arm: a, names, test: compile(a.test, inst.meta.varNames, names), path: `${path}/arm${i}` };
    });
    let current = -1;
    let armLocals = null;
    let blocks = null;
    function update(first = false, changes = null) {
      const value = safeEval(fn, inst.vars, locals, expr);
      let pick = -1;
      for (let i = 0; i < arms.length; i++) {
        const a = arms[i];
        const scope = Object.create(locals || EMPTY_LOCALS);
        scope.__m = value;
        if (a.arm.binding) scope[a.arm.binding] = a.arm.bindingExpr === '__m.value' ? value?.value : value;
        if (safeEval(a.test, inst.vars, scope, a.arm.test)) {
          pick = i;
          break;
        }
      }
      if (pick === current && blocks) {
        const prevVal = armLocals.__m;
        armLocals.__m = value;
        let armChanges = changes;
        if (arms[pick].arm.binding) {
          const nextBind = arms[pick].arm.bindingExpr === '__m.value' ? value?.value : value;
          if (armLocals[arms[pick].arm.binding] !== nextBind) {
            armLocals[arms[pick].arm.binding] = nextBind;
            if (armChanges) armChanges = mergeDeps(armChanges, new Set([arms[pick].arm.binding, '__m']));
          }
        } else if (prevVal !== value && armChanges) {
          armChanges = mergeDeps(armChanges, new Set(['__m']));
        }
        for (const b of blocks) b.update(armChanges);
        return;
      }
      if (blocks) {
        for (const b of blocks) {
          b.dispose();
          removeBlock(b);
        }
        if (wrapped) el.textContent = '';
        blocks = null;
      }
      current = pick;
      if (pick < 0) return;
      const a = arms[pick];
      armLocals = Object.create(locals || null);
      armLocals.__m = value;
      if (a.arm.binding) armLocals[a.arm.binding] = a.arm.bindingExpr === '__m.value' ? value?.value : value;
      if (wrapped && first && claimed) enterHydrate(el, true);
      blocks = a.arm.children.map((ch, i) => mountNode(ch, inst, a.names, armLocals, `${a.path}/${i}`));
      if (wrapped) {
        for (const b of blocks) appendBlock(el, b);
        if (first && claimed) leaveHydrate();
      } else if (!(first && hydrating)) {
        const parent = range.end.parentNode || range._frag;
        for (const b of blocks) insertBlockBefore(parent, b, range.end);
      }
    }
    update(true, null);
    if (wrapped) {
      return {
        el,
        update: (changes) => update(false, changes),
        dispose() { if (blocks) for (const b of blocks) b.dispose(); blocks = null; },
      };
    }
    return {
      isRange: true,
      start: range.start,
      end: range.end,
      _frag: range._frag,
      el: range.start,
      get blocks() { return blocks || EMPTY_ARRAY; },
      update: (changes) => update(false, changes),
      dispose() {
        if (blocks) for (const b of blocks) b.dispose();
        blocks = null;
      },
    };
  }

  // Router { Route("/orders/:id") { params => ... } Route("*") { ... } }
  function mountRouter(node, inst, localNames, locals, path) {
    const wrapped = Boolean(legacyWrappers.router && !inRestrictedParent);
    let el = null;
    let claimed = false;
    let range = null;
    if (wrapped) {
      const c = claim('div');
      el = c.el;
      claimed = c.claimed;
      if (!claimed) {
        el.className = 'f4-router';
        el.style.display = 'contents';
      }
    } else {
      range = createRange('router');
    }
    const routes = node.children
      .filter((ch) => ch.tag === 'Route')
      .map((r, i) => {
        const patExpr = r.namedArgs.path !== undefined ? r.namedArgs.path : r.args[0];
        return {
          node: r,
          patFn: compile(patExpr, inst.meta.varNames, localNames),
          patExpr,
          binding: r.listBinding,
          names: r.listBinding ? dedupe([...localNames, r.listBinding]) : localNames,
          path: `${path}/route${i}`,
        };
      });
    let current = -1;
    let routeLocals = null;
    let blocks = null;
    function update(first = false, changes = null) {
      let pick = -1;
      let matchedParams = {};
      for (let i = 0; i < routes.length; i++) {
        const pat = safeEval(routes[i].patFn, inst.vars, locals, routes[i].patExpr);
        const m = matchRoute(pat, route.path);
        if (m) {
          pick = i;
          matchedParams = m;
          break;
        }
      }
      route.params = matchedParams;
      if (pick === current && blocks) {
        let routeChanges = changes;
        if (routes[pick].binding) {
          routeLocals[routes[pick].binding] = matchedParams;
          if (routeChanges && routeChanges.has('route')) {
            routeChanges = mergeDeps(routeChanges, new Set([routes[pick].binding]));
          }
        }
        for (const b of blocks) b.update(routeChanges);
        return;
      }
      if (blocks) {
        for (const b of blocks) {
          b.dispose();
          removeBlock(b);
        }
        if (wrapped) el.textContent = '';
        blocks = null;
      }
      current = pick;
      if (pick < 0) return;
      const r = routes[pick];
      routeLocals = Object.create(locals || null);
      if (r.binding) routeLocals[r.binding] = matchedParams;
      if (wrapped && first && claimed) enterHydrate(el, true);
      blocks = r.node.children.map((ch, i) => mountNode(ch, inst, r.names, routeLocals, `${r.path}/${i}`));
      if (wrapped) {
        for (const b of blocks) appendBlock(el, b);
        if (first && claimed) leaveHydrate();
      } else if (!(first && hydrating)) {
        const parent = range.end.parentNode || range._frag;
        for (const b of blocks) insertBlockBefore(parent, b, range.end);
      }
    }
    update(true, null);
    if (wrapped) {
      return {
        el,
        update: (changes) => update(false, changes),
        dispose() { if (blocks) for (const b of blocks) b.dispose(); blocks = null; },
      };
    }
    return {
      isRange: true,
      start: range.start,
      end: range.end,
      _frag: range._frag,
      el: range.start,
      get blocks() { return blocks || EMPTY_ARRAY; },
      update: (changes) => update(false, changes),
      dispose() {
        if (blocks) for (const b of blocks) b.dispose();
        blocks = null;
      },
    };
  }

  function listNeedsWrapper(node) {
    if (inRestrictedParent) return false;
    if (legacyWrappers.list) return true;
    if (node.style && (node.style.cls || (node.style.dynamic && node.style.dynamic.length))) return true;
    if (node.events && Object.keys(node.events).length) return true;
    const na = node.namedArgs || EMPTY;
    for (const k in na) {
      if (k === 'empty' || k === 'key') continue;
      return true;
    }
    return false;
  }

  function mountList(node, inst, localNames, locals, path) {
    const wrapped = listNeedsWrapper(node);
    let el = null;
    let claimed = false;
    let range = null;
    if (wrapped) {
      const c = claim('div');
      el = c.el;
      claimed = c.claimed;
      if (!claimed) {
        el.className = 'f4-list';
        addClasses(el, compileStyle(node.style).cls);
      }
    } else {
      range = createRange('list');
    }

    const itemsFn = compile(node.listExpr, inst.meta.varNames, localNames);
    const emptyExpr = node.namedArgs && node.namedArgs.empty;
    const emptyFn = emptyExpr !== undefined ? compile(emptyExpr, inst.meta.varNames, localNames) : null;
    const binding = node.listBinding;
    const bindingSet = binding ? Object.freeze(new Set([binding])) : null;
    const childLocalNames = binding ? dedupe([...localNames, binding]) : localNames;
    const rows = new Map(); // key -> { key, locals, blocks, item, index, seen }
    let prevRows = [];
    let rowOuterDeps = null;
    let emptyEl = null;
    let listGen = 0;
    const attrFns = [];
    if (wrapped) {
      for (const [arg, attr] of [['role', 'role'], ['label', 'aria-label'], ['id', 'id']]) {
        const ex = node.namedArgs?.[arg];
        if (ex !== undefined) attrFns.push({ attr, ex, fn: compile(ex, inst.meta.varNames, localNames) });
      }
      for (const [argName, argExpr] of Object.entries(node.namedArgs || {})) {
        if (argName.startsWith('data_') && argName.length > 5) {
          attrFns.push({
            attr: prefixedAttr('data', argName.slice(5)),
            ex: argExpr,
            fn: compile(argExpr, inst.meta.varNames, localNames),
            isData: true,
          });
        }
      }
    }
    const ariaEx = wrapped ? node.namedArgs?.aria : undefined;
    const ariaFn = ariaEx !== undefined ? compile(ariaEx, inst.meta.varNames, localNames) : null;
    const dataEx = wrapped ? node.namedArgs?.data : undefined;
    const dataFn = dataEx !== undefined ? compile(dataEx, inst.meta.varNames, localNames) : null;
    let prevListDataKeys = [];
    const ownDeps = mergeDeps(
      exprDeps(node.listExpr),
      emptyExpr !== undefined ? exprDeps(emptyExpr) : null,
      ...attrFns.map((a) => exprDeps(a.ex)),
      ariaEx !== undefined ? exprDeps(ariaEx) : null,
      dataEx !== undefined ? exprDeps(dataEx) : null,
    );
    if (wrapped && node.events && Object.keys(node.events).length) registerEvents(el, node, inst, localNames, locals);

    const hostParent = () => (wrapped ? el : (range.end.parentNode || range._frag));
    const endAnchor = () => (wrapped ? null : range.end);

    function update(changes = null) {
      if (changes && !needsUpdate(ownDeps, changes)) {
        for (const row of rows.values()) {
          for (const b of row.blocks) b.update(changes);
        }
        return;
      }
      if (wrapped) {
        for (const a of attrFns) {
          const val = safeEval(a.fn, inst.vars, locals, a.ex);
          if (a.isData) setDataAttr(el, a.attr, val);
          else setAttr(el, a.attr, val);
        }
        if (ariaFn) {
          const obj = safeEval(ariaFn, inst.vars, locals, ariaEx) || {};
          for (const k of Object.keys(obj)) setAttr(el, prefixedAttr('aria', k), obj[k]);
        }
        if (dataFn) {
          const obj = safeEval(dataFn, inst.vars, locals, dataEx);
          const keys = obj && typeof obj === 'object' ? Object.keys(obj) : [];
          for (const k of prevListDataKeys) if (!keys.includes(k)) removeAttr(el, prefixedAttr('data', k));
          for (const k of keys) setDataAttr(el, prefixedAttr('data', k), obj[k]);
          prevListDataKeys = keys;
        }
      }
      let items = safeEval(itemsFn, inst.vars, locals, node.listExpr);
      if (!Array.isArray(items)) items = items == null ? [] : Array.from(items);

      // Only render `.f4-list-empty` when `empty:` is explicitly specified!
      if (items.length === 0 && emptyFn) {
        if (!emptyEl) {
          emptyEl = doc.createElement('div');
          emptyEl.className = 'f4-list-empty';
        }
        const msg = safeEval(emptyFn, inst.vars, locals, emptyExpr);
        emptyEl.textContent = msg ?? '';
        emptyEl.hidden = msg == null || msg === '';
      } else if (emptyEl && emptyEl.parentNode) {
        emptyEl.remove();
      }

      const hasGlobals = Boolean(pendingGlobalForFlush && pendingGlobalForFlush.size > 0);
      const updateUnchangedRows = !changes || !rowOuterDeps || needsUpdate(rowOuterDeps, changes) || inst.subtreeDirty || hasGlobals;
      const parent = hostParent();
      const refEnd = endAnchor();

      if (items.length > 0 && items.length >= prevRows.length && prevRows.length > 0) {
        let prefixMatches = true;
        for (let i = 0; i < prevRows.length; i++) {
          if (prevRows[i].item !== items[i]) {
            prefixMatches = false;
            break;
          }
        }
        if (prefixMatches) {
          if (items.length === prevRows.length) {
            if (updateUnchangedRows) {
              for (let i = 0; i < prevRows.length; i++) {
                const blocks = prevRows[i].blocks;
                for (let j = 0; j < blocks.length; j++) blocks[j].update(changes);
              }
            }
            return;
          }
          let canPureAppend = !hydrating;
          for (let i = prevRows.length; i < items.length; i++) {
            if (rows.has(itemKey(items[i], i))) {
              canPureAppend = false;
              break;
            }
          }
          if (canPureAppend) {
            if (updateUnchangedRows) {
              for (let i = 0; i < prevRows.length; i++) {
                const blocks = prevRows[i].blocks;
                for (let j = 0; j < blocks.length; j++) blocks[j].update(changes);
              }
            }
            for (let i = prevRows.length; i < items.length; i++) {
              const item = items[i];
              const key = itemKey(item, i);
              const rl = Object.create(locals);
              if (binding) rl[binding] = item;
              const row = { key, locals: rl, blocks: null, item, index: i, seen: listGen };
              row.blocks = node.children.map((c, ci) => mountNode(c, inst, childLocalNames, rl, `${path}/${key}/${ci}`));
              for (let j = 0; j < row.blocks.length; j++) insertBlockBefore(parent, row.blocks[j], refEnd);
              rows.set(key, row);
              prevRows.push(row);
            }
            return;
          }
        }
      }

      const gen = ++listGen;
      const nextRows = new Array(items.length);
      const isInitialEmptyMount = rows.size === 0 && !hydrating;
      let mountedNewRow = false;
      let survivingReordered = false;
      let lastReusedIndex = -1;
      let reusedCount = 0;
      const rNodes = node.children;
      const rLen = rNodes.length;
      for (let i = 0; i < items.length; i++) {
        const item = items[i];
        let key = itemKey(item, i);
        let row = isInitialEmptyMount ? undefined : rows.get(key);
        if (row && row.seen === gen) {
          key = `${key}#${i}`;
          row = rows.get(key);
        }
        if (!row) {
          if (!isInitialEmptyMount) mountedNewRow = true;
          const rl = Object.create(locals);
          if (binding) rl[binding] = item;
          const blocks = new Array(rLen);
          for (let ci = 0; ci < rLen; ci++) {
            const b = mountNode(rNodes[ci], inst, childLocalNames, rl, `${path}/${key}/${idxStr(ci)}`);
            blocks[ci] = b;
            if (isInitialEmptyMount) insertBlockBefore(parent, b, refEnd);
          }
          row = { key, locals: rl, blocks, item, index: i, seen: gen };
          if (!rowOuterDeps) {
            const rawDeps = mergeDeps(...blocks.map((b) => b.deps || b.propDeps || STAR_SET));
            if (rawDeps === STAR_SET || rawDeps.has('*') || !binding) {
              rowOuterDeps = rawDeps;
            } else {
              const filtered = new Set(rawDeps);
              filtered.delete(binding);
              rowOuterDeps = filtered.size === 0 ? EMPTY_SET : Object.freeze(filtered);
            }
          }
          rows.set(key, row);
        } else {
          row.seen = gen;
          reusedCount++;
          if (row.index < lastReusedIndex) survivingReordered = true;
          lastReusedIndex = row.index;
          row.index = i;
          if (row.item !== item) {
            row.item = item;
            if (binding) row.locals[binding] = item;
            const rowChanges = changes && bindingSet
              ? mergeDeps(changes, bindingSet)
              : bindingSet;
            for (let j = 0; j < row.blocks.length; j++) row.blocks[j].update(rowChanges);
          } else if (updateUnchangedRows) {
            for (let j = 0; j < row.blocks.length; j++) row.blocks[j].update(changes);
          }
        }
        nextRows[i] = row;
      }

      if (reusedCount !== prevRows.length) {
        for (let i = 0; i < prevRows.length; i++) {
          const r = prevRows[i];
          if (r.seen !== gen) {
            for (let j = 0; j < r.blocks.length; j++) {
              r.blocks[j].dispose();
              removeBlock(r.blocks[j]);
            }
            rows.delete(r.key);
          }
        }
      }
      prevRows = nextRows;

      if (items.length === 0) {
        if (emptyEl && !emptyEl.parentNode) {
          if (refEnd) parent.insertBefore(emptyEl, refEnd);
          else parent.appendChild(emptyEl);
        }
        return;
      }
      if (!mountedNewRow && !survivingReordered && !hydrating) return;
      if (hydrating && !wrapped) return; // claimed children stay in-place; appendBlock will bracket range.start/end!
      const canMove = typeof parent.moveBefore === 'function';
      let cursor = wrapped ? el.firstChild : range.start.nextSibling;
      for (let i = 0; i < nextRows.length; i++) {
        const blocks = nextRows[i].blocks;
        for (let j = 0; j < blocks.length; j++) {
          cursor = moveBlockBefore(parent, blocks[j], cursor, canMove);
        }
      }
    }

    if (wrapped) enterHydrate(el, claimed);
    update();
    if (wrapped) leaveHydrate();

    if (wrapped) {
      return {
        el,
        update,
        dispose() {
          for (const row of rows.values()) for (const b of row.blocks) b.dispose();
          rows.clear();
        },
      };
    }
    return {
      isRange: true,
      start: range.start,
      end: range.end,
      _frag: range._frag,
      el: range.start,
      get blocks() {
        const out = [];
        for (let i = 0; i < prevRows.length; i++) for (const b of prevRows[i].blocks) out.push(b);
        return out;
      },
      update,
      dispose() {
        for (const row of rows.values()) for (const b of row.blocks) b.dispose();
        rows.clear();
      },
    };
  }

  // VirtualList(items, item_height: 40, height: 400, overscan: 4) { item => ... }
  // Mounts only the visible window of items and keeps scroll smooth for 10,000+ rows.
  function mountVirtualList(node, inst, localNames, locals, path) {
    const c = claim('div');
    const el = c.el;
    if (!c.claimed) {
      el.className = 'f4-virtual-list';
      addClasses(el, compileStyle(node.style).cls);
      el.style.overflowY = 'auto';
      el.style.position = 'relative';
    }
    const spacer = doc.createElement('div');
    spacer.className = 'f4-virtual-spacer';
    spacer.style.position = 'relative';
    spacer.style.width = '100%';
    el.appendChild(spacer);

    const itemsFn = compile(node.listExpr, inst.meta.varNames, localNames);
    const na = node.namedArgs || EMPTY;
    const itemHeightFn = na.item_height !== undefined ? compile(na.item_height, inst.meta.varNames, localNames) : null;
    const heightFn = na.height !== undefined ? compile(na.height, inst.meta.varNames, localNames) : null;
    const overscanFn = na.overscan !== undefined ? compile(na.overscan, inst.meta.varNames, localNames) : null;
    const binding = node.listBinding;
    const childLocalNames = binding ? dedupe([...localNames, binding]) : localNames;
    const mounted = new Map(); // index -> { wrap, locals, blocks, item }
    let latestItems = EMPTY_ARRAY;
    let itemH = 40;
    let viewH = 400;
    let overscan = 4;

    function syncWindow(changes = null) {
      const scrollTop = el.scrollTop || 0;
      const total = latestItems.length;
      spacer.style.height = `${total * itemH}px`;
      const start = Math.max(0, Math.floor(scrollTop / itemH) - overscan);
      const end = Math.min(total, Math.ceil((scrollTop + viewH) / itemH) + overscan);

      for (const [idx, rec] of mounted) {
        if (idx < start || idx >= end) {
          for (const b of rec.blocks) b.dispose();
          rec.wrap.remove();
          mounted.delete(idx);
        }
      }
      for (let i = start; i < end; i++) {
        const item = latestItems[i];
        let rec = mounted.get(i);
        if (!rec) {
          const wrap = doc.createElement('div');
          wrap.className = 'f4-virtual-row';
          wrap.style.position = 'absolute';
          wrap.style.top = '0';
          wrap.style.left = '0';
          wrap.style.right = '0';
          wrap.style.transform = `translateY(${i * itemH}px)`;
          const rl = Object.create(locals);
          if (binding) rl[binding] = item;
          const blocks = node.children.map((ch, ci) => mountNode(ch, inst, childLocalNames, rl, `${path}/v${i}/${ci}`));
          for (const b of blocks) appendBlock(wrap, b);
          spacer.appendChild(wrap);
          rec = { wrap, locals: rl, blocks, item };
          mounted.set(i, rec);
        } else {
          rec.wrap.style.transform = `translateY(${i * itemH}px)`;
          if (rec.item !== item) {
            rec.item = item;
            if (binding) rec.locals[binding] = item;
            for (const b of rec.blocks) b.update(null);
          } else if (changes) {
            for (const b of rec.blocks) b.update(changes);
          }
        }
      }
    }

    const onScroll = () => syncWindow(null);
    el.addEventListener('scroll', onScroll, { passive: true });

    function update(changes = null) {
      let items = safeEval(itemsFn, inst.vars, locals, node.listExpr);
      if (!Array.isArray(items)) items = items == null ? [] : Array.from(items);
      latestItems = items;
      if (itemHeightFn) itemH = Math.max(1, Number(safeEval(itemHeightFn, inst.vars, locals, na.item_height)) || 40);
      if (heightFn) {
        const hVal = safeEval(heightFn, inst.vars, locals, na.height);
        viewH = typeof hVal === 'number' ? hVal : parseFloat(String(hVal)) || 400;
        el.style.height = typeof hVal === 'number' ? `${hVal}px` : String(hVal);
      } else if (!el.style.height) {
        el.style.height = `${viewH}px`;
      }
      if (overscanFn) overscan = Math.max(0, Number(safeEval(overscanFn, inst.vars, locals, na.overscan)) || 4);
      syncWindow(changes);
    }

    update(null);
    return {
      el,
      update,
      dispose() {
        el.removeEventListener('scroll', onScroll);
        for (const rec of mounted.values()) for (const b of rec.blocks) b.dispose();
        mounted.clear();
      },
    };
  }

  let pendingGlobalForFlush = null;

  // ---- scheduling ----------------------------------------------------------
  function invalidate() {
    if (scheduled || destroyed) return;
    scheduled = true;
    queueMicrotask(flush);
  }

  function flush() {
    scheduled = false;
    if (destroyed) return;
    const globalChanges = new Set(pendingGlobalChanges);
    pendingGlobalChanges.clear();
    // a context's `let` may read other contexts: bring them all up to date
    for (const [ctxName, ctx] of contexts) {
      recomputeContext(ctx);
      const last = ctx.lastValues || {};
      for (const k of ctx.varNames) {
        if (ctx.obj[k] !== last[k]) {
          globalChanges.add(ctxName);
          last[k] = ctx.obj[k];
        }
      }
      ctx.lastValues = last;
    }
    pendingGlobalForFlush = globalChanges;
    updateInstance(rootInst, globalChanges);
    pendingGlobalForFlush = null;
    flushHostMounts();
    callbacks.onRender?.(getSnapshot());
  }

  function getSnapshot() {
    const out = [];
    for (const inst of instances.values()) {
      const stores = {};
      for (const n of inst.meta.storeNames) stores[n] = inst.vars[n];
      const props = {};
      for (const n of inst.meta.propNames) props[n] = inst.vars[n];
      out.push({ key: inst.key, viewName: inst.viewName, state: inst.state, stores, props });
    }
    return out;
  }

  function forceStateTransition(instanceKey, nextState, payload) {
    const inst = instances.get(instanceKey);
    if (!inst) return;
    const from = inst.state;
    inst.state = nextState;
    inst.statePayload = Array.isArray(payload) ? payload : EMPTY_ARRAY;
    markDirty(inst, null);
    callbacks.onTransition?.({ instanceKey, viewName: inst.viewName, from, to: nextState, manual: true, payload: inst.statePayload });
    flush();
  }

  function dispatch(e) {
    if (e[HANDLED]) return;
    e[HANDLED] = true;
    const root = e.currentTarget || container;
    const type = e.type;
    // capture phase (`on_click_capture`): outermost element first, as in React
    let path = null;
    for (let t = e.target; t && t !== root; t = t.parentNode) {
      if (t[CAPTURE]?.[type]) {
        path = [];
        for (let u = e.target; u && u !== root; u = u.parentNode) path.push(u);
        break;
      }
    }
    if (path) {
      for (let i = path.length - 1; i >= 0; i--) {
        const fn = path[i][CAPTURE]?.[type];
        if (fn) {
          fn(e);
          if (e.cancelBubble) return; // e.stop_propagation()
        }
      }
    }
    // enter/leave, media, load, scroll…: only the element it happened to
    if (NON_BUBBLING.has(type)) {
      const fn = e.target?.[HANDLERS]?.[type];
      if (fn) fn(e);
      return;
    }
    let t = e.target;
    while (t && t !== root) {
      const h = t[HANDLERS];
      const fn = h && h[type];
      // Innermost handler wins: a button inside a clickable row must not
      // also trigger the row. A handler returns false to pass the event on.
      if (fn && fn(e) !== false) return;
      if (e.cancelBubble) return;
      t = t.parentNode;
    }
    if (type === 'keydown' && !e.defaultPrevented) handleAriaArrows(e);
  }

  // ---- drag and drop (in-app payloads; other drags pass through) -------------
  const closestIn = (map, node, root = container) => {
    for (let t = node; t && t !== root; t = t.parentNode) if (map.has(t)) return t;
    return null;
  };
  function setDropOver(el) {
    if (dropOver === el) return;
    dropOver?.classList.remove('f4-drop-over');
    dropOver = el;
    el?.classList.add('f4-drop-over');
  }
  function endDrag() {
    if (!dragging) return;
    dragging.el.classList.remove('f4-drag-source');
    container.classList.remove('f4-dragging');
    setDropOver(null);
    const { el, payload } = dragging;
    dragging = null;
    el[HANDLERS]?.dragend?.(payload);
  }
  function onDrag(e) {
    const root = e.currentTarget || container;
    switch (e.type) {
      case 'dragstart': {
        const src = closestIn(dragSources, e.target, root);
        if (!src) return;
        const { payload, text } = dragSources.get(src)();
        dragging = { payload, el: src };
        e.dataTransfer.effectAllowed = 'copyMove';
        e.dataTransfer.setData('text/plain', text || '');
        e.dataTransfer.setData('application/x-foar', String(rid));
        src.classList.add('f4-drag-source');
        container.classList.add('f4-dragging');
        src[HANDLERS]?.dragstart?.(payload);
        return;
      }
      case 'dragover': {
        if (!dragging) return;
        const target = closestIn(dropTargets, e.target, root);
        setDropOver(target);
        if (target) {
          e.preventDefault();
          e.dataTransfer.dropEffect = 'move';
        }
        return;
      }
      case 'dragleave':
        if (dropOver && !dropOver.contains(e.relatedTarget)) setDropOver(null);
        return;
      case 'drop': {
        if (!dragging) return;
        const target = closestIn(dropTargets, e.target, root);
        if (!target) return;
        e.preventDefault();
        const payload = dragging.payload;
        endDrag();
        dropTargets.get(target)()(payload);
        return;
      }
      case 'dragend':
        endDrag();
    }
  }

  // ---- state-scoped keyboard shortcuts (`on_key("Escape") { ... }` & `a11y { escape: ... }`) ----
  const hasKeyHandlers = ast.views.some((v) => v.states.some((s) => (s.keyHandlers && s.keyHandlers.length) || s.a11y?.escape));
  function onDocKeyDown(e) {
    if (destroyed) return;
    const inEditable = isEditableTarget(e.target);
    const openDialog = e.target?.closest?.('dialog[open]') || null;
    // innermost first: a menu or sheet handles Escape before the view around it
    for (const inst of [...instances.values()].reverse()) {
      if (inst.disposed) continue;
      // Don't let an outer view's Escape steal native <dialog> cancel/on_close
      if (openDialog && e.key === 'Escape' && inst.host && !openDialog.contains(inst.host)) continue;
      const st = inst.meta.states.get(inst.state);
      if (!st) continue;
      if (e.key === 'Escape' && st.decl.a11y?.escape) {
        e.preventDefault();
        invokeEffect(inst, st.decl.a11y.escape);
        return;
      }
      if (!st.decl.keyHandlers || !st.decl.keyHandlers.length) continue;
      for (const kh of st.decl.keyHandlers) {
        if (inEditable && !comboAllowsInInput(kh.combo)) continue;
        if (matchesKeyCombo(e, kh.combo)) {
          e.preventDefault();
          runEffect(inst, kh.body, []);
          invalidate();
          return;
        }
      }
    }
  }

  function destroy() {
    if (destroyed) return;
    destroyed = true;
    for (const clean of runtimeCleanups) {
      try { clean(); } catch {}
    }
    runtimeCleanups.length = 0;
    refs.clear();
    for (const region of Object.values(liveRegions)) region.remove();
    for (const t of asyncTimers) clearTimeout(t);
    asyncTimers.clear();
    if (hasKeyHandlers) doc.removeEventListener('keydown', onDocKeyDown);
    if (win && (routerMode === 'history' || routerMode === 'hash')) {
      win.removeEventListener(routerMode === 'hash' ? 'hashchange' : 'popstate', onPopState);
    }
    unlisten(container);
    resizeObserver?.disconnect();
    disposeInstance(rootInst);
    if (ownsStyleEl) styleEl.remove();
    container.textContent = '';
  }

  // ---- boot ----------------------------------------------------------------
  const rootInst = createInstance(callbacks.rootKey || 'root', rootViewDecl, callbacks.props || {}, null, null);
  if (!hydrating) container.textContent = '';
  const rootEl = mountInstance(rootInst, true);
  if (rootEl.parentNode !== container) container.appendChild(rootEl);
  hydrating = false;
  hyCursor = null;
  hyStack.length = 0;
  deferHostMounts = false;
  flushHostMounts();
  listen(container);
  if (hasKeyHandlers) doc.addEventListener('keydown', onDocKeyDown);
  callbacks.onRender?.(getSnapshot());

  return {
    renderApp: flush,
    flush,
    getSnapshot,
    forceStateTransition,
    invokeEffect(instanceKey, effectName, arg) {
      const inst = instances.get(instanceKey);
      if (inst) invokeEffect(inst, effectName, arg);
    },
    /** Run a context effect from host code: `app.call('Library.Trash', id)`. */
    call(name, ...args) {
      const [ctxName, efName] = String(name).split('.');
      const fn = contexts.get(ctxName)?.obj[efName];
      if (typeof fn !== 'function') throw new Error(`FOAR: no context effect ${name}`);
      fn(...args);
    },
    /**
     * Atomically replace one or more stores from an external subscription.
     * Derived `let`s are recomputed and the DOM update is batched just like an
     * effect. Functions receive a read-only context snapshot and return a patch.
     */
    setContext(name, values) {
      const ctx = contexts.get(name);
      if (!ctx) throw new Error(`FOAR: no context ${name}`);
      const current = {};
      for (const store of ctx.storeNames) current[store] = ctx.obj[store];
      const patch = typeof values === 'function' ? values(Object.freeze(current)) : values;
      if (!patch || typeof patch !== 'object' || Array.isArray(patch)) {
        throw new TypeError(`FOAR: setContext(${name}) expects a store patch object`);
      }
      for (const key of Object.keys(patch)) {
        if (!ctx.storeNames.includes(key)) throw new Error(`FOAR: ${name}.${key} is not a writable context store`);
      }
      for (const [key, value] of Object.entries(patch)) ctx.obj[key] = value;
      recomputeAllContexts();
      invalidate();
      const out = {};
      for (const n of ctx.varNames) out[n] = ctx.obj[n];
      return out;
    },
    /** A context's stores and lets (read-only copy): `app.getContext('Library').notes`. */
    getContext(name) {
      const ctx = contexts.get(name);
      if (!ctx) return undefined;
      const out = {};
      for (const n of ctx.varNames) out[n] = ctx.obj[n];
      return out;
    },
    /** DOM node exposed by `Host(name: "…")`; null after it unmounts. */
    getHost(name) { return hosts.get(String(name)) ?? null; },
    /** DOM node exposed by `#ref_name` or `ref: "…"`; null after it unmounts. */
    getRef(name) { return refs.get(String(name)) ?? null; },
    /** Switch language: every t() re-evaluates in one flush. */
    setLocale(next) {
      if (!next) return;
      i18n.setLocale(next);
      applyLocale();
      pendingGlobalChanges.add('t');
      flush();
    },
    getLocale: () => i18n.locale,
    t,
    navigate,
    replace,
    getRoute: () => ({ ...route, params: { ...route.params }, query: { ...route.query } }),
    destroy,
  };
}

/**
 * Hydrate server-rendered HTML in place (adopts existing DOM nodes without
 * recreating them and restores serialized state from `<script id="__foar_state__">`).
 */
export function hydrate(ast, container, callbacks = {}) {
  return createFoarRuntime(ast, container, { ...callbacks, hydrate: true });
}

/**
 * Partial Islands Hydration: discovers `[data-f4-island]` boundaries inside
 * `root` and hydrates only interactive islands according to their `client:`
 * strategy (`"load"`, `"idle"`, or `"visible"`), leaving static HTML untouched.
 */
export function hydrateIslands(root, ast, callbacks = {}) {
  const doc = root?.ownerDocument || root || (typeof document !== 'undefined' ? document : null);
  if (!doc) return { islands: [], destroy() {} };
  const scope = root && typeof root.querySelectorAll === 'function' ? root : doc;
  const nodes = Array.from(scope.querySelectorAll('[data-f4-island]'));
  const active = [];
  const observers = [];
  const timers = [];

  let initialState = callbacks.initialState || null;
  if (!initialState) {
    const stateEl = doc.getElementById('__foar_state__');
    if (stateEl?.textContent) {
      try { initialState = JSON.parse(stateEl.textContent); } catch {}
    }
  }

  function hydrateOne(el) {
    if (el.dataset.f4Hydrated === 'true') return null;
    const viewName = el.dataset.f4Island;
    const viewDecl = ast.views.find((v) => v.name === viewName);
    if (!viewDecl) return null;
    el.dataset.f4Hydrated = 'true';
    let props = {};
    if (el.dataset.f4Props) {
      try { props = JSON.parse(el.dataset.f4Props); } catch {}
    }
    const subAst = {
      ...ast,
      views: [viewDecl, ...ast.views.filter((v) => v !== viewDecl)],
    };
    const rootKey = el.firstElementChild?.dataset?.key || `island:${viewName}`;
    const rt = createFoarRuntime(subAst, el, {
      ...callbacks,
      hydrate: true,
      initialState,
      rootKey,
      props,
    });
    const rec = { el, viewName, runtime: rt };
    active.push(rec);
    return rt;
  }

  for (const el of nodes) {
    const mode = (el.dataset.f4Hydrate || 'load').toLowerCase();
    if (mode === 'idle') {
      const win = doc.defaultView || (typeof window !== 'undefined' ? window : null);
      if (win && typeof win.requestIdleCallback === 'function') {
        const id = win.requestIdleCallback(() => hydrateOne(el));
        timers.push(() => win.cancelIdleCallback(id));
      } else {
        const id = setTimeout(() => hydrateOne(el), 1);
        timers.push(() => clearTimeout(id));
      }
    } else if (mode === 'visible') {
      const win = doc.defaultView || (typeof window !== 'undefined' ? window : null);
      if (win && typeof win.IntersectionObserver === 'function') {
        const obs = new win.IntersectionObserver((entries) => {
          if (entries.some((e) => e.isIntersecting)) {
            obs.disconnect();
            hydrateOne(el);
          }
        });
        obs.observe(el);
        observers.push(obs);
      } else {
        hydrateOne(el);
      }
    } else {
      hydrateOne(el);
    }
  }

  return {
    islands: active,
    hydrateElement: hydrateOne,
    destroy() {
      for (const cancel of timers) cancel();
      for (const obs of observers) obs.disconnect();
      for (const rec of active) rec.runtime?.destroy?.();
      active.length = 0;
    },
  };
}

/**
 * Zero-DOM Server-Side Rendering (runs in Node, Deno, Bun, Edge workers).
 * Returns `{ html, css, state, head }`.
 */
export function renderToString(ast, options = {}) {
  normalizeCompactAst(ast);
  const rootViewDecl = ast.views[0];
  if (!rootViewDecl) return { html: '', css: '', state: { route: '/', instances: {}, contexts: {} }, head: '' };

  const viewMap = new Map(ast.views.map((v) => [v.name, v]));
  const i18n = options.i18n && typeof options.i18n.t === 'function' ? options.i18n : createI18n(options.i18n || {});
  const t = i18n.t;
  const t_key = (key) => key;
  const parsed = parseUrl(options.url || '/');
  const route = { path: parsed.path, query: parsed.query, hash: parsed.hash, params: {} };
  const noop = () => {};
  const externs = Object.assign(
    Object.create(null),
    { random_uuid, t, t_key, route, navigate: noop, replace: noop, announce: noop, focus: noop, __f4Contains, __f4IsEmpty, __f4Clone },
    options.bindings || {},
  );
  const staticProgram = ast.__foarCompiled || EMPTY;
  let externNames = EMPTY_ARRAY;
  const compile = (expr, varNames, localNames = EMPTY_ARRAY) =>
    compileExpr(expr, varNames, localNames, staticProgram.expressions?.[expr], externs, externNames);
  Object.assign(externs, buildFunctions(ast, externs));
  const serializedInstances = {};
  const serializedContexts = {};
  let ssrCatchDepth = 0;

  const evalSafe = (expr, vn, vars, ln, locals) => {
    try {
      return compile(expr, vn, ln)(vars, locals);
    } catch (err) {
      if (ssrCatchDepth > 0) throw err;
      return undefined;
    }
  };

  for (const ctxDecl of ast.contexts || []) {
    externs[ctxDecl.name] = {};
  }
  externNames = Object.keys(externs).filter((n) => /^[A-Za-z_$][\w$]*$/.test(n));
  for (const ctxDecl of contextsInOrder(ast.contexts)) {
    const storeNames = ctxDecl.stores.map((s) => s.name);
    const derivedNames = (ctxDecl.derived || []).map((d) => d.name);
    const varNames = dedupe([...storeNames, ...derivedNames]);
    const obj = externs[ctxDecl.name];
    const snap = {};
    for (const st of ctxDecl.stores) {
      obj[st.name] = evalSafe(st.initExpr, varNames, obj, EMPTY_ARRAY, EMPTY_LOCALS);
      snap[st.name] = obj[st.name];
    }
    for (const d of ctxDecl.derived || []) {
      obj[d.name] = evalSafe(d.expr, varNames, obj, EMPTY_ARRAY, EMPTY_LOCALS);
    }
    for (const ef of ctxDecl.effects || []) obj[ef.name] = noop;
    serializedContexts[ctxDecl.name] = snap;
  }

  function attrsStr(pairs) {
    let s = '';
    for (const [k, v] of pairs) {
      if (!k || v === undefined || v === null || v === false) continue;
      if (v === true) s += ` ${k}="true"`;
      else s += ` ${k}="${escapeHtml(v)}"`;
    }
    return s;
  }

  function styleAttr(st, vn, vars, ln, locals) {
    if (!st || !st.dynamic || !st.dynamic.length) return null;
    const parts = [];
    for (const d of st.dynamic) {
      const css = inlineStyleToCss(d.key, evalSafe(d.expr, vn, vars, ln, locals));
      if (css) parts.push(css);
    }
    return parts.length ? parts.join(';') : null;
  }

  function renderView(key, decl, props, slotCtx = null, hostAttrs = [], isRoot = false) {
    const propNames = decl.params.map((p) => p.name);
    const storeNames = decl.stores.map((s) => s.name);
    const derivedNames = (decl.derived || []).map((d) => d.name);
    const regionNames = (decl.regions || []).map((r) => r.name);
    const varNames = dedupe([...propNames, ...storeNames, ...derivedNames, ...regionNames]);
    const vars = {};
    for (const p of decl.params) {
      vars[p.name] = props[p.name] !== undefined || p.default === undefined ? props[p.name] : evalSafe(p.default, EMPTY_ARRAY, EMPTY, EMPTY_ARRAY, EMPTY_LOCALS);
    }
    for (const reg of decl.regions || EMPTY_ARRAY) {
      const rInit = reg.initialState || reg.states[0]?.name || 'Initial';
      vars[reg.name] = { state: rInit, is(s) { return this.state === s; } };
    }
    for (const s of decl.stores) vars[s.name] = evalSafe(s.initExpr, varNames, vars, EMPTY_ARRAY, EMPTY_LOCALS);
    for (const d of decl.derived || []) vars[d.name] = evalSafe(d.expr, varNames, vars, EMPTY_ARRAY, EMPTY_LOCALS);

    const firstState = (decl.initialState && decl.states.find((s) => s.name === decl.initialState)) || decl.states[0];
    const stateName = firstState ? firstState.name : 'Initial';
    const storesSnap = {};
    for (const s of storeNames) storesSnap[s] = vars[s];
    serializedInstances[key] = { state: stateName, stores: storesSnap };

    const inner = firstState
      ? firstState.render.map((n, i) => renderNode(n, key, decl.name, varNames, vars, EMPTY_ARRAY, EMPTY_LOCALS, String(i), slotCtx)).join('')
      : '';
    const wrapperless = !isRoot && decl.wrapperless === true && hostAttrs.length === 0 && !(decl.animations && decl.animations.length);
    if (wrapperless) {
      if (firstState && firstState.render.length === 1 && /^<[a-zA-Z]/.test(inner)) {
        const viewCls = `f4-view-${decl.name}`;
        const m = inner.match(/^<([a-zA-Z][^\s/>]*)([^>]*)>/);
        if (m) {
          const fullTag = m[0];
          if (/\bclass="([^"]*)"/.test(fullTag)) {
            return fullTag.replace(/\bclass="([^"]*)"/, `class="$1 ${viewCls}"`) + inner.slice(fullTag.length);
          }
          return `<${m[1]} class="${viewCls}"${m[2]}>` + inner.slice(fullTag.length);
        }
      }
      return inner;
    }
    const cls = ['f4-view-host', `f4-view-${decl.name}`, decl.style?.cls].filter(Boolean).join(' ');
    const st = styleAttr(decl.style, varNames, vars, EMPTY_ARRAY, EMPTY_LOCALS);
    return `<div${attrsStr([['class', cls], ['data-view-name', decl.name], ['data-key', key], ['data-state-name', stateName], ['style', st], ...hostAttrs])}>${inner}</div>`;
  }

  function ssrChildSlotName(ch, vn, vars, ln, locals) {
    const expr = ch.namedArgs && ch.namedArgs.slot;
    if (expr === undefined) return 'default';
    const v = evalSafe(expr, vn, vars, ln, locals);
    return v == null || v === '' ? 'default' : String(v);
  }

  const ssrWrappers = ast.wrappers || EMPTY;
  function ssrListNeedsWrapper(node, inRestricted) {
    if (inRestricted) return false;
    if (ssrWrappers.list) return true;
    if (node.style && (node.style.cls || (node.style.dynamic && node.style.dynamic.length))) return true;
    if (node.events && Object.keys(node.events).length) return true;
    const na = node.namedArgs || EMPTY;
    for (const k in na) {
      if (k === 'empty' || k === 'key') continue;
      return true;
    }
    return false;
  }

  function renderNode(node, instKey, viewName, vn, vars, ln, locals, path, slotCtx, forceRootView = false, inRestricted = false) {
    if (viewMap.has(node.tag)) {
      const childDecl = viewMap.get(node.tag);
      const paramSet = new Set(childDecl.params.map((p) => p.name));
      const props = {};
      const hostAttrs = [];
      node.args.forEach((expr, i) => {
        const p = childDecl.params[i];
        if (p) props[p.name] = evalSafe(expr, vn, vars, ln, locals);
      });
      for (const [name, expr] of Object.entries(node.namedArgs)) {
        if (name === 'slot') continue;
        if (!paramSet.has(name) && name === 'data') {
          const obj = evalSafe(expr, vn, vars, ln, locals) || {};
          for (const [k, v] of Object.entries(obj)) hostAttrs.push([prefixedAttr('data', k), v]);
          continue;
        }
        if (!paramSet.has(name) && name.startsWith('data_') && name.length > 5) {
          hostAttrs.push([prefixedAttr('data', name.slice(5)), evalSafe(expr, vn, vars, ln, locals)]);
          continue;
        }
        props[name] = evalSafe(expr, vn, vars, ln, locals);
      }
      const nextSlot = node.children && node.children.length
        ? { nodes: node.children, instKey, viewName, vn, vars, ln, locals, path, slotCtx }
        : null;
      return renderView(`${instKey}/${path}`, childDecl, props, nextSlot, hostAttrs, forceRootView);
    }
    if (node.tag === 'Slot') {
      const nameExpr = node.namedArgs.name !== undefined ? node.namedArgs.name : node.args[0];
      const wanted = nameExpr !== undefined ? String(evalSafe(nameExpr, vn, vars, ln, locals) ?? 'default') : 'default';
      const projected = slotCtx
        ? slotCtx.nodes.filter((ch) => ssrChildSlotName(ch, slotCtx.vn, slotCtx.vars, slotCtx.ln, slotCtx.locals) === wanted)
        : [];
      let inner = '';
      if (projected.length > 0) {
        inner = projected.map((c, i) => renderNode(c, slotCtx.instKey, slotCtx.viewName, slotCtx.vn, slotCtx.vars, slotCtx.ln, slotCtx.locals, `${slotCtx.path}/slot-${wanted}/${i}`, slotCtx.slotCtx, false, inRestricted)).join('');
      } else if (node.children && node.children.length > 0) {
        inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/fallback/${i}`, slotCtx, false, inRestricted)).join('');
      }
      return ssrWrappers.slot && !inRestricted ? `<div class="f4-slot" style="display:contents">${inner}</div>` : inner;
    }
    if (node.tag === 'Island') {
      const clientExpr = node.namedArgs.client !== undefined ? node.namedArgs.client : node.args[0];
      const strategy = clientExpr !== undefined ? String(evalSafe(clientExpr, vn, vars, ln, locals) ?? 'load') : 'load';
      const firstChild = node.children[0];
      const isView = firstChild && viewMap.has(firstChild.tag);
      let islandAttrs = [['class', 'f4-island'], ['style', 'display:contents']];
      if (isView) {
        const childDecl = viewMap.get(firstChild.tag);
        const islandProps = {};
        firstChild.args.forEach((expr, i) => {
          const p = childDecl.params[i];
          if (p) islandProps[p.name] = evalSafe(expr, vn, vars, ln, locals);
        });
        for (const [name, expr] of Object.entries(firstChild.namedArgs || {})) {
          if (name === 'slot') continue;
          islandProps[name] = evalSafe(expr, vn, vars, ln, locals);
        }
        islandAttrs.push(['data-f4-island', firstChild.tag]);
        islandAttrs.push(['data-f4-hydrate', strategy]);
        if (Object.keys(islandProps).length) islandAttrs.push(['data-f4-props', JSON.stringify(islandProps)]);
      }
      const inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/isl${i}`, slotCtx, i === 0 && isView)).join('');
      return `<div${attrsStr(islandAttrs)}>${inner}</div>`;
    }
    if (node.tag === 'Portal') {
      const targetExpr = node.namedArgs.target !== undefined ? node.namedArgs.target : node.args[0];
      const sel = targetExpr !== undefined ? String(evalSafe(targetExpr, vn, vars, ln, locals) ?? 'body') : 'body';
      const inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/portal/${i}`, slotCtx)).join('');
      return `<div class="f4-portal" data-portal-target="${escapeHtml(sel)}">${inner}</div>`;
    }
    if (node.tag === 'Catch') {
      ssrCatchDepth++;
      let inner = '';
      try {
        inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/try/${i}`, slotCtx, false, inRestricted)).join('');
      } catch (err) {
        ssrCatchDepth--;
        const errObj = { message: err?.message || String(err), view: viewName };
        if (node.elseChildren && node.elseChildren.length) {
          const fbLn = node.fallbackBinding ? dedupe([...ln, node.fallbackBinding]) : ln;
          const fbScope = Object.create(locals || null);
          if (node.fallbackBinding) fbScope[node.fallbackBinding] = errObj;
          inner = node.elseChildren.map((c, i) => renderNode(c, instKey, viewName, vn, vars, fbLn, fbScope, `${path}/fallback/${i}`, slotCtx, false, inRestricted)).join('');
        }
        return ssrWrappers.catch && !inRestricted ? `<div class="f4-catch" style="display:contents">${inner}</div>` : inner;
      }
      ssrCatchDepth--;
      return ssrWrappers.catch && !inRestricted ? `<div class="f4-catch" style="display:contents">${inner}</div>` : inner;
    }
    if (node.tag === 'If') {
      const cond = node.args[0] !== undefined ? Boolean(evalSafe(node.args[0], vn, vars, ln, locals)) : false;
      const list = cond ? node.children : node.elseChildren || null;
      const inner = list ? list.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${cond ? 'if' : 'else'}${i}`, slotCtx, false, inRestricted)).join('') : '';
      return ssrWrappers.if && !inRestricted ? `<div class="f4-if" style="display:contents">${inner}</div>` : inner;
    }
    if (node.tag === 'Match') {
      const value = evalSafe(node.args[0], vn, vars, ln, locals);
      let inner = '';
      for (let i = 0; i < (node.arms || []).length; i++) {
        const a = node.arms[i];
        const names = a.binding ? [...ln, '__m', a.binding] : [...ln, '__m'];
        const scope = Object.create(locals || null);
        scope.__m = value;
        if (a.binding) scope[a.binding] = a.bindingExpr === '__m.value' ? value?.value : value;
        if (evalSafe(a.test, vn, vars, names, scope)) {
          inner = a.children.map((c, ci) => renderNode(c, instKey, viewName, vn, vars, names, scope, `${path}/arm${i}/${ci}`, slotCtx, false, inRestricted)).join('');
          break;
        }
      }
      return ssrWrappers.match && !inRestricted ? `<div class="f4-match" style="display:contents">${inner}</div>` : inner;
    }
    if (node.tag === 'Router') {
      const routes = node.children.filter((c) => c.tag === 'Route');
      let inner = '';
      for (let i = 0; i < routes.length; i++) {
        const r = routes[i];
        const patExpr = r.namedArgs.path !== undefined ? r.namedArgs.path : r.args[0];
        const pat = evalSafe(patExpr, vn, vars, ln, locals);
        const m = matchRoute(pat, route.path);
        if (m) {
          route.params = m;
          const names = r.listBinding ? dedupe([...ln, r.listBinding]) : ln;
          const scope = Object.create(locals || null);
          if (r.listBinding) scope[r.listBinding] = m;
          inner = r.children.map((c, ci) => renderNode(c, instKey, viewName, vn, vars, names, scope, `${path}/route${i}/${ci}`, slotCtx, false, inRestricted)).join('');
          break;
        }
      }
      return ssrWrappers.router && !inRestricted ? `<div class="f4-router" style="display:contents">${inner}</div>` : inner;
    }
    if (node.tag === 'List' || node.tag === 'VirtualList') {
      let items = evalSafe(node.listExpr, vn, vars, ln, locals);
      if (!Array.isArray(items)) items = items == null ? [] : Array.from(items);
      const isVirtual = node.tag === 'VirtualList';
      const wrapped = isVirtual || ssrListNeedsWrapper(node, inRestricted);
      const cls = [isVirtual ? 'f4-virtual-list' : 'f4-list', node.style?.cls].filter(Boolean).join(' ');
      const attrs = [['class', cls]];
      if (wrapped) {
        if (node.namedArgs?.role !== undefined) attrs.push(['role', evalSafe(node.namedArgs.role, vn, vars, ln, locals)]);
        if (node.namedArgs?.label !== undefined) attrs.push(['aria-label', evalSafe(node.namedArgs.label, vn, vars, ln, locals)]);
        if (node.namedArgs?.aria !== undefined) {
          const obj = evalSafe(node.namedArgs.aria, vn, vars, ln, locals) || {};
          for (const [k, v] of Object.entries(obj)) attrs.push([prefixedAttr('aria', k), v]);
        }
        if (node.namedArgs?.data !== undefined) {
          const obj = evalSafe(node.namedArgs.data, vn, vars, ln, locals) || {};
          for (const [k, v] of Object.entries(obj)) attrs.push([prefixedAttr('data', k), v]);
        }
        for (const [argName, argExpr] of Object.entries(node.namedArgs || {})) {
          if (argName.startsWith('data_') && argName.length > 5) {
            attrs.push([prefixedAttr('data', argName.slice(5)), evalSafe(argExpr, vn, vars, ln, locals)]);
          }
        }
      }
      let innerHtml = '';
      if (items.length === 0) {
        if (node.namedArgs?.empty !== undefined) {
          const msg = evalSafe(node.namedArgs.empty, vn, vars, ln, locals);
          innerHtml = msg == null || msg === '' ? `<div class="f4-list-empty" hidden></div>` : `<div class="f4-list-empty">${escapeHtml(msg)}</div>`;
        }
      } else {
        const binding = node.listBinding;
        const childLn = binding ? dedupe([...ln, binding]) : ln;
        const seen = new Set();
        innerHtml = items.map((item, idx) => {
          let k = item !== null && typeof item === 'object' ? (item.id !== undefined ? `i:${item.id}` : item.key !== undefined ? `k:${item.key}` : `n:${idx}`) : typeof item === 'string' || typeof item === 'number' ? `v:${item}` : `n:${idx}`;
          if (seen.has(k)) k = `${k}#${idx}`;
          seen.add(k);
          const rl = Object.create(locals);
          if (binding) rl[binding] = item;
          return node.children.map((c, ci) => renderNode(c, instKey, viewName, vn, vars, childLn, rl, `${path}/${k}/${ci}`, slotCtx, false, wrapped ? false : inRestricted)).join('');
        }).join('');
      }
      return wrapped ? `<div${attrsStr(attrs)}>${innerHtml}</div>` : innerHtml;
    }

    // Standard elements
    const na = node.namedArgs || {};
    const commonAttrs = (baseCls, extra = []) => {
      const extraCls = na.class !== undefined ? evalSafe(na.class, vn, vars, ln, locals) : null;
      const cls = [baseCls, node.style?.cls, extraCls].filter(Boolean).join(' ');
      const out = [...(cls ? [['class', cls]] : []), ...extra];
      const st = styleAttr(node.style, vn, vars, ln, locals);
      if (st) out.push(['style', st]);
      if (na.id !== undefined) out.push(['id', evalSafe(na.id, vn, vars, ln, locals)]);
      if (node.refName) out.push(['data-f4-ref', node.refName]);
      if (na.disabled !== undefined && Boolean(evalSafe(na.disabled, vn, vars, ln, locals))) {
        out.push(['disabled', '']);
        out.push(['aria-disabled', 'true']);
      }
      if (na.title !== undefined && node.tag !== 'Image') out.push(['title', evalSafe(na.title, vn, vars, ln, locals)]);
      if (na.label !== undefined) out.push(['aria-label', evalSafe(na.label, vn, vars, ln, locals)]);
      if (na.role !== undefined) out.push(['role', evalSafe(na.role, vn, vars, ln, locals)]);
      if (na.tab_index !== undefined) out.push(['tabindex', evalSafe(na.tab_index, vn, vars, ln, locals)]);
      if (na.aria !== undefined) {
        const obj = evalSafe(na.aria, vn, vars, ln, locals) || {};
        for (const [k, v] of Object.entries(obj)) out.push([prefixedAttr('aria', k), v]);
      }
      if (na.data !== undefined) {
        const obj = evalSafe(na.data, vn, vars, ln, locals) || {};
        for (const [k, v] of Object.entries(obj)) out.push([prefixedAttr('data', k), v]);
      }
      if (na.attrs !== undefined) {
        const obj = evalSafe(na.attrs, vn, vars, ln, locals) || {};
        for (const [k, v] of Object.entries(obj)) {
          const name = String(k).toLowerCase();
          if (!/^[a-z][a-z0-9:_-]*$/.test(name) || name.startsWith('on')) continue;
          const val = name === 'href' || name === 'src' ? safeUrl(v, name === 'src') : v;
          out.push([name, val === true ? '' : val]);
        }
      }
      for (const [argName, argExpr] of Object.entries(na)) {
        if (argName.startsWith('data_') && argName.length > 5) {
          out.push([prefixedAttr('data', argName.slice(5)), evalSafe(argExpr, vn, vars, ln, locals)]);
        }
      }
      return attrsStr(out);
    };

    switch (node.tag) {
      case 'Heading': {
        const hm = headingMeta(node);
        const lvl = clampHeadingLevel(hm.levelExpr !== undefined && hm.levelExpr !== null ? evalSafe(hm.levelExpr, vn, vars, ln, locals) : 2);
        const inner = node.children.length > 0
          ? node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('')
          : escapeHtml(hm.textExpr !== undefined ? evalSafe(hm.textExpr, vn, vars, ln, locals) ?? '' : '');
        return `<h${lvl}${commonAttrs(`f4-heading f4-h${lvl}`)}>${inner}</h${lvl}>`;
      }
      case 'Text': {
        const inner = node.children.length > 0
          ? node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('')
          : escapeHtml(node.args[0] ? evalSafe(node.args[0], vn, vars, ln, locals) ?? '' : '');
        const extra = node.events.on_click || node.events.on_double_click ? [['data-clickable', '']] : [];
        return `<div${commonAttrs('f4-text', extra)}>${inner}</div>`;
      }
      case 'Button': {
        const btnType = na.type !== undefined ? String(evalSafe(na.type, vn, vars, ln, locals) || 'button') : 'button';
        const textExpr = na.text !== undefined ? na.text : node.args[0];
        const inner = node.children.length > 0
          ? node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('')
          : escapeHtml(textExpr !== undefined ? evalSafe(textExpr, vn, vars, ln, locals) ?? '' : (na.label === undefined && na.title === undefined ? 'Button' : ''));
        return `<button${commonAttrs('f4-button', [['type', btnType]])}>${inner}</button>`;
      }
      case 'Link': {
        const hrefExpr = na.to !== undefined ? na.to : na.href !== undefined ? na.href : node.args[0];
        const href = hrefExpr !== undefined ? (() => { const h = String(evalSafe(hrefExpr, vn, vars, ln, locals) ?? '/'); return h === '' ? '' : safeUrl(h) || '#'; })() : '/';
        const active = parseUrl(href).path === route.path;
        const extra = [['href', href], ['aria-current', active ? 'page' : null]];
        if (na.target !== undefined) extra.push(['target', evalSafe(na.target, vn, vars, ln, locals)]);
        if (na.rel !== undefined) extra.push(['rel', evalSafe(na.rel, vn, vars, ln, locals)]);
        const inner = node.children.length > 0
          ? node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('')
          : escapeHtml(node.args[1] !== undefined ? evalSafe(node.args[1], vn, vars, ln, locals) ?? '' : href);
        return `<a${commonAttrs('f4-link', extra)}>${inner}</a>`;
      }
      case 'Input': {
        const type = na.type !== undefined
          ? String(evalSafe(na.type, vn, vars, ln, locals) || 'text')
          : na.secure !== undefined
            ? (Boolean(evalSafe(na.secure, vn, vars, ln, locals)) ? 'password' : 'text')
            : 'text';
        const valExpr = na.value !== undefined ? na.value : node.args[0];
        const val = valExpr !== undefined ? evalSafe(valExpr, vn, vars, ln, locals) ?? '' : '';
        const ph = na.placeholder !== undefined ? evalSafe(na.placeholder, vn, vars, ln, locals) : null;
        const extra = [['type', type], ['value', String(val)], ['placeholder', ph]];
        for (const a of ['name', 'maxlength', 'minlength', 'pattern', 'autocomplete', 'accept', 'min', 'max', 'step']) {
          if (na[a] !== undefined) extra.push([a, evalSafe(na[a], vn, vars, ln, locals)]);
        }
        for (const b of ['readonly', 'required', 'multiple']) {
          if (na[b] !== undefined && Boolean(evalSafe(na[b], vn, vars, ln, locals))) extra.push([b, '']);
        }
        return `<input${commonAttrs('f4-input', extra)}>`;
      }
      case 'TextArea': {
        const valExpr = na.value !== undefined ? na.value : node.args[0];
        const val = valExpr !== undefined ? evalSafe(valExpr, vn, vars, ln, locals) ?? '' : '';
        const ph = na.placeholder !== undefined ? evalSafe(na.placeholder, vn, vars, ln, locals) : null;
        return `<textarea${commonAttrs('f4-textarea', [['placeholder', ph]])}>${escapeHtml(val)}</textarea>`;
      }
      case 'Checkbox': {
        const checked = na.checked !== undefined && Boolean(evalSafe(na.checked, vn, vars, ln, locals));
        return `<input${commonAttrs('f4-checkbox', [['type', 'checkbox']])}${checked ? ' checked' : ''}>`;
      }
      case 'RichText': {
        const valExpr = na.value !== undefined ? na.value : node.args[0];
        const htmlVal = valExpr !== undefined ? sanitizeHtml(evalSafe(valExpr, vn, vars, ln, locals) ?? '') : '';
        return `<div${commonAttrs('f4-richtext', [['contenteditable', 'true'], ['role', 'textbox'], ['aria-multiline', 'true']])}>${htmlVal}</div>`;
      }
      case 'Image': {
        const srcExpr = na.src !== undefined ? na.src : node.args[0];
        const src = srcExpr !== undefined ? safeUrl(evalSafe(srcExpr, vn, vars, ln, locals), true) || null : null;
        const alt = na.alt !== undefined ? evalSafe(na.alt, vn, vars, ln, locals) ?? '' : '';
        return `<img${commonAttrs('f4-image', [['src', src], ['alt', alt], ['loading', 'lazy'], ['decoding', 'async']])}>`;
      }
      case 'Spinner': {
        const txt = node.args[0] ? evalSafe(node.args[0], vn, vars, ln, locals) ?? '' : 'Loading...';
        return `<div${commonAttrs('f4-spinner-wrap', [['role', 'status']])}><div class="f4-spinner-ring" aria-hidden="true"></div><span>${escapeHtml(txt)}</span></div>`;
      }
      case 'Host': {
        const nameExpr = na.name !== undefined ? na.name : na.ref !== undefined ? na.ref : na.id;
        const name = nameExpr !== undefined ? evalSafe(nameExpr, vn, vars, ln, locals) : null;
        const inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('');
        return `<div${commonAttrs('f4-host', name ? [['data-f4-host', name]] : [])}>${inner}</div>`;
      }
      case 'Video':
      case 'Audio': {
        const isVideo = node.tag === 'Video';
        const tag = isVideo ? 'video' : 'audio';
        const srcExpr = na.src !== undefined ? na.src : node.args[0];
        const src = srcExpr !== undefined ? safeUrl(evalSafe(srcExpr, vn, vars, ln, locals), true) || null : null;
        const extra = [['src', src]];
        if (isVideo && na.poster !== undefined) extra.push(['poster', safeUrl(evalSafe(na.poster, vn, vars, ln, locals), true) || null]);
        if (na.preload !== undefined) extra.push(['preload', evalSafe(na.preload, vn, vars, ln, locals)]);
        for (const name of isVideo ? ['controls', 'autoplay', 'loop', 'muted', 'playsinline'] : ['controls', 'autoplay', 'loop', 'muted']) {
          if (na[name] !== undefined && Boolean(evalSafe(na[name], vn, vars, ln, locals))) extra.push([name, '']);
        }
        return `<${tag}${commonAttrs(isVideo ? 'f4-video' : 'f4-audio', extra)}></${tag}>`;
      }
      case 'Iframe': {
        const srcExpr = na.src !== undefined ? na.src : node.args[0];
        const extra = [];
        if (srcExpr !== undefined) extra.push(['src', safeUrl(evalSafe(srcExpr, vn, vars, ln, locals)) || null]);
        for (const attr of ['srcdoc', 'sandbox', 'allow', 'loading', 'width', 'height']) {
          if (na[attr] !== undefined) extra.push([attr, evalSafe(na[attr], vn, vars, ln, locals)]);
        }
        return `<iframe${commonAttrs('f4-iframe', extra)}></iframe>`;
      }
      case 'Canvas': {
        const extra = [];
        for (const name of ['width', 'height']) if (na[name] !== undefined) extra.push([name, evalSafe(na[name], vn, vars, ln, locals)]);
        return `<canvas${commonAttrs('f4-canvas', extra)}></canvas>`;
      }
      case 'Svg': {
        const extra = [['xmlns', SVG_NS]];
        for (const [name, attr] of [['view_box', 'viewBox'], ['width', 'width'], ['height', 'height'], ['preserve_aspect_ratio', 'preserveAspectRatio'], ['fill', 'fill'], ['stroke', 'stroke'], ['stroke_width', 'stroke-width']]) {
          if (na[name] !== undefined) extra.push([attr, evalSafe(na[name], vn, vars, ln, locals)]);
        }
        const inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx, false, true)).join('');
        return `<svg${commonAttrs('f4-svg', extra)}>${inner}</svg>`;
      }
      case 'Dialog': {
        const inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('');
        const isOpen = na.open === undefined ? true : Boolean(evalSafe(na.open, vn, vars, ln, locals));
        return `<dialog${commonAttrs('f4-dialog', isOpen ? [['open', '']] : [])}>${inner}</dialog>`;
      }
      case 'Form': {
        const inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('');
        return `<form${commonAttrs('f4-form')}>${inner}</form>`;
      }
      case 'Select': {
        const valExpr = na.value !== undefined ? na.value : node.args[0];
        const selVal = valExpr !== undefined ? String(evalSafe(valExpr, vn, vars, ln, locals) ?? '') : null;
        const inner = node.children.map((c, i) => {
          if (c.tag === 'Option') {
            const cna = c.namedArgs || {};
            const ovExpr = cna.value !== undefined ? cna.value : c.args[0];
            const olExpr = cna.value !== undefined ? (c.args[0] ?? ovExpr) : (c.args[1] ?? c.args[0]);
            const ov = ovExpr !== undefined ? String(evalSafe(ovExpr, vn, vars, ln, locals) ?? '') : '';
            const ol = olExpr !== undefined ? String(evalSafe(olExpr, vn, vars, ln, locals) ?? '') : '';
            return `<option class="f4-option" value="${escapeHtml(ov)}"${selVal === ov ? ' selected' : ''}>${escapeHtml(ol)}</option>`;
          }
          return renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx, false, true);
        }).join('');
        return `<select${commonAttrs('f4-select')}>${inner}</select>`;
      }
      case 'Option': {
        const ovExpr = na.value !== undefined ? na.value : node.args[0];
        const olExpr = na.value !== undefined ? (node.args[0] ?? ovExpr) : (node.args[1] ?? node.args[0]);
        const ov = ovExpr !== undefined ? String(evalSafe(ovExpr, vn, vars, ln, locals) ?? '') : '';
        const ol = olExpr !== undefined ? String(evalSafe(olExpr, vn, vars, ln, locals) ?? '') : '';
        return `<option${commonAttrs('f4-option', [['value', ov]])}>${escapeHtml(ol)}</option>`;
      }
      case 'Slider': {
        const valExpr = na.value !== undefined ? na.value : node.args[0];
        const val = valExpr !== undefined ? String(evalSafe(valExpr, vn, vars, ln, locals) ?? '0') : '0';
        const min = na.min !== undefined ? String(evalSafe(na.min, vn, vars, ln, locals)) : null;
        const max = na.max !== undefined ? String(evalSafe(na.max, vn, vars, ln, locals)) : null;
        const step = na.step !== undefined ? String(evalSafe(na.step, vn, vars, ln, locals)) : null;
        return `<input${commonAttrs('f4-slider', [['type', 'range'], ['value', val], ['min', min], ['max', max], ['step', step]])}>`;
      }
      case 'Progress': {
        const valExpr = na.value !== undefined ? na.value : node.args[0];
        const val = valExpr !== undefined ? String(evalSafe(valExpr, vn, vars, ln, locals) ?? '0') : '0';
        const max = na.max !== undefined ? String(evalSafe(na.max, vn, vars, ln, locals)) : null;
        return `<progress${commonAttrs('f4-progress', [['value', val], ['max', max]])}></progress>`;
      }
      case 'Row':
      case 'Column': {
        const base = node.tag === 'Row' ? 'f4-row' : 'f4-column';
        const inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('');
        return `<div${commonAttrs(base)}>${inner}</div>`;
      }
      case 'El': {
        const rawTag = na.tag !== undefined ? String(evalSafe(na.tag, vn, vars, ln, locals) || 'div') : 'div';
        const safeTag = /^[a-z][a-z0-9-]*$/i.test(rawTag) ? rawTag.toLowerCase() : 'div';
        const inner = node.children.length > 0
          ? node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('')
          : escapeHtml(node.args[0] ? evalSafe(node.args[0], vn, vars, ln, locals) ?? '' : '');
        return `<${safeTag}${commonAttrs('')}>${inner}</${safeTag}>`;
      }
      default: {
        if (SEMANTIC_LEAF_TAGS[node.tag]) {
          const [htmlTag, baseCls] = SEMANTIC_LEAF_TAGS[node.tag];
          const extra = [];
          if (node.tag === 'Label') {
            const fExpr = na.for !== undefined ? na.for : na.html_for;
            if (fExpr !== undefined) extra.push(['for', evalSafe(fExpr, vn, vars, ln, locals)]);
          } else if (node.tag === 'Th' || node.tag === 'Td') {
            for (const a of ['colspan', 'rowspan', 'scope']) if (na[a] !== undefined) extra.push([a, evalSafe(na[a], vn, vars, ln, locals)]);
          }
          const inner = node.children.length > 0
            ? node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx)).join('')
            : escapeHtml(node.args[0] ? evalSafe(node.args[0], vn, vars, ln, locals) ?? '' : '');
          return `<${htmlTag}${commonAttrs(baseCls, extra)}>${inner}</${htmlTag}>`;
        }
        if (SEMANTIC_BOX_TAGS[node.tag]) {
          const [htmlTag, baseCls] = SEMANTIC_BOX_TAGS[node.tag];
          const extra = node.tag === 'Details' && na.open !== undefined && Boolean(evalSafe(na.open, vn, vars, ln, locals)) ? [['open', '']] : [];
          const restrictedKids = SSR_RESTRICTED_TAGS.has(node.tag);
          const inner = node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx, false, restrictedKids)).join('');
          return `<${htmlTag}${commonAttrs(baseCls, extra)}>${inner}</${htmlTag}>`;
        }
        if (SVG_CHILD_TAGS[node.tag]) {
          const svgTag = SVG_CHILD_TAGS[node.tag];
          const extra = [];
          for (const k in na) {
            const attr = SVG_ATTR_MAP[k];
            if (attr) extra.push([attr, evalSafe(na[k], vn, vars, ln, locals)]);
          }
          const inner = node.tag === 'SvgText'
            ? escapeHtml(node.args[0] ? evalSafe(node.args[0], vn, vars, ln, locals) ?? '' : '')
            : node.children.map((c, i) => renderNode(c, instKey, viewName, vn, vars, ln, locals, `${path}/${i}`, slotCtx, false, true)).join('');
          return `<${svgTag}${commonAttrs('', extra)}>${inner}</${svgTag}>`;
        }
        return `<div>${escapeHtml(`[Unknown element: ${node.tag}]`)}</div>`;
      }
    }
  }

  const html = renderView('root', rootViewDecl, {}, null, [], true);
  const css = `${baseCss(options)}\n${ast.css || ''}`;
  const state = { route: options.url || '/', instances: serializedInstances, contexts: serializedContexts };
  const safeState = JSON.stringify(state).replace(/</g, '\\u003c');
  const head = `<style data-f4-ssr>${css}</style>\n<script id="__foar_state__" type="application/json">${safeState}</script>`;
  return { html, css, state, head };
}

/**
 * Async SSR with route data loaders.
 * Accepts `options.load(route)` and/or `options.loaders` (`{ "/orders/:id": async (params, route) => data }`).
 * Loaded values are merged into `options.bindings` before rendering and included on `result.data`.
 */
export async function renderToStringAsync(ast, options = {}) {
  const parsed = parseUrl(options.url || '/');
  const routeInfo = { path: parsed.path, query: parsed.query, hash: parsed.hash, params: {} };
  const extraBindings = {};
  let loadedData = null;

  if (options.loaders && typeof options.loaders === 'object') {
    for (const [pattern, loader] of Object.entries(options.loaders)) {
      if (typeof loader !== 'function') continue;
      const params = matchRoute(pattern, routeInfo.path);
      if (params) {
        routeInfo.params = params;
        loadedData = await loader(params, routeInfo);
        break;
      }
    }
  }
  if (typeof options.load === 'function') {
    const res = await options.load(routeInfo);
    if (res !== undefined) {
      loadedData = loadedData && typeof loadedData === 'object' && typeof res === 'object'
        ? { ...loadedData, ...res }
        : res;
    }
  }
  if (loadedData !== null && loadedData !== undefined) {
    extraBindings.loaderData = () => loadedData;
    if (typeof loadedData === 'object' && !Array.isArray(loadedData)) {
      if (loadedData.bindings && typeof loadedData.bindings === 'object') {
        Object.assign(extraBindings, loadedData.bindings);
      } else {
        for (const [k, v] of Object.entries(loadedData)) {
          extraBindings[k] = typeof v === 'function' ? v : () => v;
        }
      }
    }
  }
  const merged = { ...options, bindings: { ...extraBindings, ...(options.bindings || {}) } };
  const out = renderToString(ast, merged);
  return { ...out, data: loadedData };
}

/**
 * Streaming SSR returning a standard Web `ReadableStream` (Node, Deno, Bun, Edge).
 * Flushes `<style data-f4-ssr>` (and optional `shellBefore`) immediately while
 * awaiting async route loaders, then streams rendered HTML + state script + `shellAfter`.
 */
export function renderToStream(ast, options = {}) {
  const encode = options.encoding === 'string' ? (s) => s : (() => {
    const enc = new TextEncoder();
    return (s) => enc.encode(s);
  })();
  const css = `${baseCss(options)}\n${ast.css || ''}`;
  return new ReadableStream({
    async start(controller) {
      try {
        if (options.shellBefore) controller.enqueue(encode(String(options.shellBefore)));
        controller.enqueue(encode(`<style data-f4-ssr>${css}</style>\n`));
        const { html, state } = await renderToStringAsync(ast, options);
        const safeState = JSON.stringify(state).replace(/</g, '\\u003c');
        controller.enqueue(encode(html));
        controller.enqueue(encode(`\n<script id="__foar_state__" type="application/json">${safeState}</script>`));
        if (options.shellAfter) controller.enqueue(encode(String(options.shellAfter)));
        controller.close();
      } catch (err) {
        controller.error(err);
      }
    },
  });
}
