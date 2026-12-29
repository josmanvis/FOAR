import { DOM_EVENTS } from '../../foar-runtime.js';
// What the FOAR language and runtime provide, for completions and hovers.
// Keep in sync with src/parser.rs (keywords, @rules) and web/foar-runtime.js
// (elements, named arguments, events).

export const KEYWORDS = {
  view: 'Declares a view: a component with its own state machine.\n`view Name(param: Type) { store … state … }`',
  state: 'A state of the view. The first state is the initial one; each state has its own `render` and effects.',
  store: 'View-local data that survives state changes. `store name: Type = initial;`',
  effect: 'Runs in response to an event: changes stores, `transition`s to another state, or `emit`s to the parent.',
  render: 'The elements shown while the view is in this state.',
  transition: 'Moves the view to another state: `transition Editing;`',
  emit: 'Sends an event to the parent: `emit pick(id);` → the parent handles `-> on_pick(Effect)`.',
  on_enter: 'Runs when the view enters this state (on mount and state transitions).',
  on_exit: 'Runs when an async transition resolves (`on_exit(res: Type) { … }`), then usually transitions.',
  on_error: 'Runs when an async transition rejects (`on_error(err: String) { … }`).',
  on_unmount: 'Runs when leaving a state or when the view instance is disposed.',
  on_key: 'State-scoped keyboard shortcut (`on_key("Escape") { … }`, `on_key("Mod+K") { … }`).',
  animate: 'State-edge transition motion (`animate Closed -> Open { enter: fade-up; duration: 180ms; }`, supports `*` wildcards and `crossfade;`).',
  context: 'Declares a shared reactive singleton store (`context Auth { store ...; let ...; effect ... }`).',
  use: 'Subscribes a view to one or more shared reactive contexts (`use Auth;`).',
  fn: 'Declares a typed pure FOAR function (`fn format_usd(cents: i32) -> String { … }`) or used with `extern fn`.',
  data: 'Declares a typed (optionally generic) data record: `data Page<T> { items: Vec<T>, total: i32 }`.',
  theme: 'Design tokens: CSS custom properties on :root, with `@dark { … }` / `@light { … }` variants.',
  style: '`style Name { … }` declares a named style (apply with `.style(Name)` or `@use Name`); `style { … }` inside a view styles its host element.',
  css: 'A raw CSS block, copied into the stylesheet as is.',
  import: 'Makes another file or `@package` part of the program: `import "components/Row"`, `import "./Row"`, or `import "@ui/Badge"` (resolved via `foar.toml`).',
  extern: 'Declares a typed JavaScript host binding checked by the compiler: `extern fn save_note(text: String) -> Promise<bool>;`',
  fn: 'Used with `extern fn` to declare typed host functions.',
  let: 'In a view: a derived value, recomputed on every update (`let open = items.filter(|t| !t.done).len();`). In an effect: a local variable.',
  enum: 'A closed sum type / tagged union: `enum LoadState<T> { Idle, Loading, Ready(T), Failed(String) }`.',
  match: 'Picks one arm by pattern — no fall-through, and the compiler checks every case is handled (all enum variants, true/false, or a `_` arm). Supports payload destructuring `Ready(x) => …`, literals, `a | b`, ranges `1..=5`, `name if guard`, `_`.',
  Fallback: 'Follows `Catch { … } Fallback { err => … }` to render recovery UI when a subtree throws.',
  for: '`for item in items { … }` or `for i in 0..n { … }` (`..=` includes the end).',
  in: 'In a `for` loop.',
  while: '`while condition { … }`',
  loop: '`loop { … }` repeats until `break` or `return`.',
  Some: '`Some(x)` is a present value; `if let Some(x) = maybe { … }` runs when it is not null.',
  None: 'No value (null).',
  Else: '`If(cond) { … } Else If(other) { … } Else { … }`',
  if: 'Conditional in an effect.',
  else: 'Conditional branch in an effect.',
  return: 'Leaves the effect.',
  true: 'Boolean true.',
  false: 'Boolean false.',
};

export const TYPES = {
  String: 'Text.',
  bool: 'true or false.',
  i32: '32-bit integer.',
  i64: '64-bit integer (timestamps, ids).',
  f64: 'Floating-point number.',
  any: 'Any value (no type check).',
  Vec: 'A list: `Vec<Note>`.',
  Option: 'A value that may be missing: `Option<String>`.',
  Promise: 'An asynchronous host result: `Promise<bool>`.',
  Void: 'No return value.',
  Record: 'Key-value map: `Record<String, String>`.',
  CatchError: 'Error info `{ message, view }` passed to `Catch { … } Fallback { err => … }`.',
};

const COMMON = ['label', 'title', 'role', 'aria', 'data', 'tab_index', 'drag', 'drag_text', 'autofocus', 'slot', 'disabled', 'class', 'id', 'enter', 'exit'];
const ARG_DOCS = {
  enter: 'Entrance motion preset (`"fade"`, `"fade-up"`, `"fade-down"`, `"scale"`, `"slide-left"`, `"slide-right"`) or `{ preset, duration, easing }`. Honors `prefers-reduced-motion`.',
  exit: 'Exit motion preset (`"fade"`, `"fade-up"`, `"fade-down"`, `"scale"`, `"slide-left"`, `"slide-right"`) played when unmounting. Honors `prefers-reduced-motion`.',
  level: 'Heading level `1`–`6` (`<h1>`–`<h6>`) for `Heading`.',
  slot: 'Assigns this child to a named `Slot(name: "...")` outlet in a parent view.',
  disabled: 'Disables interactive controls when truthy (and sets `aria-disabled`).',
  class: 'Adds reactive extra CSS class names to the element.',
  id: 'Sets the HTML `id` attribute.',
  min: 'Minimum numeric value (Slider).',
  max: 'Maximum numeric value (Slider / Progress).',
  step: 'Step increment (Slider).',
  client: 'Partial hydration strategy for `Island`: `"load"`, `"visible"`, or `"idle"`.',
  label: 'Accessible name (`aria-label`).',
  title: 'Tooltip; for an icon Button without `label`, also its accessible name.',
  role: 'ARIA role.',
  aria: 'ARIA attributes: `aria: { expanded: open, current: selected }` (snake_case → kebab-case, null removes).',
  data: 'Custom data-* attributes: `data: { test_id: "save", index: i }` (snake_case → data-kebab-case, null/false removes) or `data_testid: "save"`.',
  tab_index: '`tabindex`.',
  drag: 'Makes the element draggable; the value is the payload `on_drop` receives.',
  drag_text: 'text/plain data for drops into other apps.',
  autofocus: 'Focus the element when it appears (when the expression is true).',
  value: 'The current value (kept in sync; read it in `on_input`).',
  placeholder: 'Placeholder text.',
  secure: 'Password field (hides the text).',
  checked: 'Whether the box is checked.',
  editable: 'Whether the rich text can be edited.',
  src: 'Image or Video URL.',
  alt: 'Alternative text for the image.',
  empty: 'Shown when the list is empty.',
  name: 'Slot name (`Slot(name: "header")`) or host handle name (`Host(name: "chart")`).',
  controls: 'Show native playback controls on `Video`.',
  poster: 'Poster frame image URL for `Video`.',
  autoplay: 'Start playing automatically (`Video`).',
  loop: 'Loop playback (`Video`).',
  muted: 'Mute audio track (`Video`).',
  playsinline: 'Play inline on mobile (`Video`).',
  preload: 'Preload hint (`"none"`, `"metadata"`, `"auto"`) for `Video`.',
  width: 'Intrinsic pixel width (`Canvas` / `Svg`).',
  height: 'Intrinsic pixel height (`Canvas` / `Svg`).',
  view_box: 'SVG `viewBox` coordinate system (`"0 0 24 24"`).',
  preserve_aspect_ratio: 'SVG `preserveAspectRatio` attribute.',
};
export const argDoc = (name) => ARG_DOCS[name] ?? '';

/** Built-in elements: signature, doc, positional args, named args, events. */
export const ELEMENTS = {
  Text: { sig: 'Text(text)', doc: 'A run of text. `{expr}` interpolates.', named: [...COMMON], events: ['on_click', 'on_double_click', 'on_context_menu', 'on_drop', 'on_drag_start', 'on_drag_end'], snippet: 'Text("${1:text}")' },
  Heading: { sig: 'Heading(level: 1..6, text)', doc: 'A semantic heading (`<h1>`–`<h6>`, WCAG 1.3.1). Default level is 2.', named: ['level', ...COMMON], events: ['on_click'], snippet: 'Heading(${1:2}, "${2:Title}")' },
  Button: { sig: 'Button(text)', doc: 'A button. Icon buttons: `Button("⋯", title: "More")`.', named: [...COMMON], events: ['on_click', 'on_double_click', 'on_context_menu', 'on_drop', 'on_blur'], snippet: 'Button("${1:Label}") -> on_click(${2:Effect})' },
  Input: { sig: 'Input(value: String, placeholder: String, secure: bool)', doc: 'A one-line text field.', named: ['value', 'placeholder', 'secure', ...COMMON], events: ['on_input', 'on_enter', 'on_blur', 'on_change'], snippet: 'Input(value: ${1:text}, placeholder: "${2}") -> on_input(${3:Effect})' },
  TextArea: { sig: 'TextArea(value: String, placeholder: String)', doc: 'A multi-line text field.', named: ['value', 'placeholder', ...COMMON], events: ['on_input', 'on_blur', 'on_change'], snippet: 'TextArea(value: ${1:text}) -> on_input(${2:Effect})' },
  Checkbox: { sig: 'Checkbox(checked: bool)', doc: 'A checkbox; `on_change` receives the new value.', named: ['checked', ...COMMON], events: ['on_change'], snippet: 'Checkbox(checked: ${1:done}) -> on_change(${2:Effect})' },
  RichText: { sig: 'RichText(value: String, placeholder: String, editable: bool)', doc: 'An editable HTML area (contenteditable); `on_input` receives its HTML.', named: ['value', 'placeholder', 'editable', ...COMMON], events: ['on_input', 'on_blur', 'on_context_menu', 'on_drop'], snippet: 'RichText(value: ${1:html}) -> on_input(${2:Effect})' },
  Image: { sig: 'Image(src: String, alt: String)', doc: 'An image.', named: ['src', 'alt', ...COMMON], events: ['on_click', 'on_drop'], snippet: 'Image(src: ${1:url}, alt: "${2}")' },
  Spinner: { sig: 'Spinner(text)', doc: 'A busy indicator with optional text.', named: [...COMMON], events: [], snippet: 'Spinner("${1:Loading…}")' },
  Row: { sig: 'Row { … }', doc: 'Lays children out horizontally (flex row, centred).', named: [...COMMON], events: ['on_click', 'on_double_click', 'on_context_menu', 'on_drop', 'on_drag_start', 'on_drag_end'], snippet: 'Row {\n    $0\n}' },
  Column: { sig: 'Column { … }', doc: 'Lays children out vertically (flex column).', named: [...COMMON], events: ['on_click', 'on_double_click', 'on_context_menu', 'on_drop', 'on_drag_start', 'on_drag_end'], snippet: 'Column {\n    $0\n}' },
  List: { sig: 'List(items, empty: element) { item => … }', doc: 'Renders one block per item, keyed by `item.id` (rows are reused, not rebuilt).', named: ['empty', 'role', 'label', 'aria', 'data'], events: ['on_context_menu', 'on_drop'], snippet: 'List(${1:items}) { ${2:item} =>\n    $0\n}' },
  If: { sig: 'If(condition) { … } Else { … }', doc: 'Shows its children while the condition is true; `Else { … }` / `Else If(…) { … }` otherwise.', named: [], events: [], snippet: 'If(${1:condition}) {\n    $0\n}' },
  Match: { sig: 'Match(value) { pattern => element, … }', doc: 'Shows the first arm whose pattern matches; the compiler checks every case is handled. The arm stays mounted (and updates) until another arm wins.', named: [], events: [], snippet: 'Match(${1:value}) {\n    ${2:pattern} => $0,\n    _ => Text(""),\n}' },
  Router: { sig: 'Router { Route("/path") { … } }', doc: 'Declarative URL router. Mounts the first matching `Route` child and updates params in place without remounting.', named: [], events: [], snippet: 'Router {\n    Route("/") { $0 }\n    Route("*") { Text("Not found") }\n}' },
  Route: { sig: 'Route("/orders/:id") { params => … }', doc: 'One route inside a `Router`. Supports `:param`, `*catchall`, and `*` wildcard; optional `params =>` binding receives matched parameters.', named: ['path'], events: [], snippet: 'Route("${1:/path}") {\n    $0\n}' },
  Link: { sig: 'Link("/path", "Label")', doc: 'Client-routed `<a href>` with automatic `aria-current="page"`. Calls `navigate()` on unmodified left-clicks.', named: ['to', 'href', 'replace', ...COMMON], events: ['on_click'], snippet: 'Link("${1:/path}", "${2:Label}")' },
  Slot: { sig: 'Slot() / Slot(name: "header") { fallback }', doc: 'Renders caller children projected into this view (default or named slot) while keeping caller scope & events.', named: ['name'], events: [], snippet: 'Slot(name: "${1:header}")' },
  Portal: { sig: 'Portal(target: "#modal-root") { … }', doc: 'Renders children into another DOM container (default `body`) with delegated events and automatic cleanup on unmount.', named: ['target'], events: [], snippet: 'Portal(target: "${1:#modal-root}") {\n    $0\n}' },
  Catch: { sig: 'Catch { … } Fallback { err => … }', doc: 'Error boundary that isolates runtime and SSR errors in its subtree without crashing sibling views.', named: [], events: [], snippet: 'Catch {\n    $0\n} Fallback { err =>\n    Text("Error: {err.message}")\n}' },
  Form: { sig: 'Form { … } -> on_submit(Submit)', doc: 'Native `<form>` container with automatic `preventDefault()` on submit.', named: [...COMMON], events: ['on_submit'], snippet: 'Form {\n    $0\n} -> on_submit(${1:Submit})' },
  Select: { sig: 'Select(value: x) { Option(value: "a", "Alpha") }', doc: 'Native `<select>` dropdown; `on_change` receives the selected string value.', named: ['value', ...COMMON], events: ['on_change', 'on_blur'], snippet: 'Select(value: ${1:val}) {\n    Option(value: "${2:a}", "${3:Alpha}")\n} -> on_change(${4:Pick})' },
  Option: { sig: 'Option(value: "a", "Alpha")', doc: 'An `<option>` entry inside a `Select`.', named: ['value', 'disabled'], events: [], snippet: 'Option(value: "${1:a}", "${2:Label}")' },
  Slider: { sig: 'Slider(value: v, min: 0, max: 100, step: 1)', doc: 'Native `<input type="range">` slider; `on_input` receives a numeric value.', named: ['value', 'min', 'max', 'step', ...COMMON], events: ['on_input', 'on_change'], snippet: 'Slider(value: ${1:val}, min: 0, max: 100, step: 1) -> on_input(${2:Set})' },
  Progress: { sig: 'Progress(value: v, max: 100)', doc: 'Native `<progress>` bar.', named: ['value', 'max', ...COMMON], events: [], snippet: 'Progress(value: ${1:val}, max: ${2:100})' },
  Island: { sig: 'Island(client: "visible" | "idle" | "load") { View() }', doc: 'Partial hydration boundary for `hydrateIslands`: leaves surrounding SSR HTML static and hydrates only this interactive island.', named: ['client'], events: [], snippet: 'Island(client: "${1:visible}") {\n    $0\n}' },
  Host: { sig: 'Host(name: "chart") { … }', doc: 'Named DOM node handle (`div.f4-host[data-f4-host]`) exposed to JS via `callbacks.onMount(el, info)`, `callbacks.onUnmount(el, info)`, and `app.getHost(name)`.', named: ['name', 'ref', ...COMMON], events: ['on_click', 'on_double_click', 'on_context_menu', 'on_drop'], snippet: 'Host(name: "${1:chart}")' },
  Video: { sig: 'Video(src: String, controls: bool, poster: String)', doc: 'Native `<video>` element.', named: ['src', 'poster', 'preload', 'controls', 'autoplay', 'loop', 'muted', 'playsinline', ...COMMON], events: ['on_click'], snippet: 'Video(src: ${1:url}, controls: true)' },
  Canvas: { sig: 'Canvas(width: i32, height: i32)', doc: 'Native `<canvas>` drawing surface. Wrap or name with `Host` / `onMount` to draw with 2D or WebGL contexts.', named: ['width', 'height', ...COMMON], events: ['on_click', 'on_double_click', 'on_context_menu'], snippet: 'Canvas(width: ${1:640}, height: ${2:360})' },
  Svg: { sig: 'Svg(view_box: "0 0 24 24", width: 24, height: 24)', doc: 'Inline `<svg>` element.', named: ['view_box', 'width', 'height', 'preserve_aspect_ratio', ...COMMON], events: ['on_click'], snippet: 'Svg(view_box: "${1:0 0 24 24}", width: ${2:24}, height: ${3:24})' },
  Dialog: { sig: 'Dialog(open: bool, label: String) { … } -> on_close(Close)', doc: 'A modal dialog on the native `<dialog>`: traps focus, makes the page behind it inert, and returns focus when it closes. Escape runs `on_close`; set `open:` to false there. Needs `label:` (its title).', named: ['open', ...COMMON], events: ['on_close', 'on_cancel'], snippet: 'Dialog(open: ${1:open}, label: "${2:Title}") {\n    $0\n} -> on_close(${3:Close})' },
};

const FOAR_EVENT_DOCS = {
  on_click: 'Click (or Enter/Space on a focusable element).',
  on_double_click: 'Double click.',
  on_input: 'Each edit; the effect receives the new value.',
  on_change: 'Committed change (Checkbox: bool; Select: string).',
  on_submit: 'Form submission (automatically calls `preventDefault()`).',
  on_enter: 'Enter pressed in a field.',
  on_context_menu: 'Right-click or the Menu key; the effect receives `{ x, y }`.',
  on_blur: 'Focus left the element.',
  on_drop: 'Something dragged with `drag:` was dropped here; the effect receives the payload.',
  on_drag_start: 'A drag started from this element.',
  on_drag_end: 'The drag from this element ended.',
};

// Everything else: React's DOM events in snake_case (web/foar-runtime.js DOM_EVENTS).
const FIELDS = [
  [/^on_(mouse|aux|pointer|got|lost)/, '`e.client_x`, `e.client_y`, `e.button`, `e.pointer_type`'],
  [/^on_(key|composition|before_input)/, '`e.key`, `e.code`, `e.shift_key`, `e.ctrl_key`, `e.alt_key`, `e.meta_key`'],
  [/^on_touch/, '`e.touches`, `e.changed_touches`'],
  [/^on_wheel/, '`e.delta_x`, `e.delta_y`'],
  [/^on_scroll/, '`e.scroll_top`, `e.scroll_left`'],
  [/^on_(copy|cut|paste)/, '`e.data`'],
  [/^on_animation/, '`e.animation_name`, `e.elapsed_time`'],
  [/^on_transition/, '`e.property_name`, `e.elapsed_time`'],
  [/^on_(play|pause|time_update|duration|ended|seek|volume|rate|progress|can_play|loaded|load_start|waiting|stalled|suspend|emptied|abort|encrypted|playing)/, '`e.current_time`, `e.duration`, `e.paused`'],
  [/^on_(focus|select|reset|invalid)/, '`e.value`'],
];
const NON_BUBBLING_NOTE = { mouseenter: 1, mouseleave: 1, pointerenter: 1, pointerleave: 1 };
export const EVENTS = {};
for (const [name, [type, bubbles]] of Object.entries(DOM_EVENTS)) {
  if (FOAR_EVENT_DOCS[name]) {
    EVENTS[name] = FOAR_EVENT_DOCS[name];
    continue;
  }
  const react = `on${name.slice(3).replace(/(^|_)([a-z])/g, (_, __, c) => c.toUpperCase())}`;
  const fields = FIELDS.find(([re]) => re.test(name))?.[1];
  EVENTS[name] =
    `\`${type}\` (React \`${react}\`). ` +
    (NON_BUBBLING_NOTE[type] ? 'Fires on this element only, not again for its children. ' : bubbles ? '' : "Doesn't bubble: fires on this element. ") +
    `The effect receives the event${fields ? `: ${fields}` : ''}, \`e.prevent_default()\`, \`e.stop_propagation()\`.`;
}
EVENTS.on_resize = "The element's size changed; the effect receives `{ width, height }` before the next paint (ResizeObserver).";
EVENTS.on_focus = 'Focus moved into the element (bubbles, like React `onFocus`). Receives the event.';
EVENTS.on_close = '`Dialog`: Escape (or a close request) asks to close it; set `open:` to false. On other elements: `close`.';


export const STYLE_AT = {
  '@hover': 'While the pointer is over the element (`:hover`).',
  '@focus': 'While focused (`:focus`).',
  '@focus-visible': 'While keyboard-focused (`:focus-visible`).',
  '@focus-within': 'While it or a child has focus.',
  '@active': 'While pressed.',
  '@disabled': 'While disabled.',
  '@first-child': 'The first child.',
  '@last-child': 'The last child.',
  '@nth-child': 'Every nth child: `@nth-child(2n) { … }`.',
  '@state': 'While the view is in a state: `@state Editing { … }`.',
  '@media': 'Media query: `@media (max-width: 700px) { … }`.',
  '@dark': 'In dark mode (`prefers-color-scheme: dark`).',
  '@light': 'In light mode.',
  '@reduced-motion': 'When the user asks for less motion.',
  '@drop-over': 'While something is dragged over this drop target.',
  '@drag-source': 'On the element being dragged.',
  '@backdrop': 'Backdrop of a modal `Dialog` (`::backdrop`).',
  '@placeholder': 'Placeholder text inside `Input`/`TextArea` (`::placeholder`).',
  '@before': 'Pseudo-element `::before`.',
  '@after': 'Pseudo-element `::after`.',
  '@selection': 'Selected text highlight (`::selection`).',
  '@use': 'Also apply a named style: `@use Card;`.',
};
export const STYLE_AT_SNIPPETS = {
  '@nth-child': '@nth-child(${1:2n}) {\n    $0\n}',
  '@state': '@state ${1:State} {\n    $0\n}',
  '@media': '@media (${1:max-width: 700px}) {\n    $0\n}',
  '@use': '@use ${1:Style};',
};

// FOAR layout shorthands plus common CSS properties, with value hints.
export const FOAR_PROPS = {
  layout: { doc: 'FOAR shorthand: `vertical` (flex column) or `horizontal` (flex row).', values: ['vertical', 'horizontal'] },
  align: { doc: 'FOAR shorthand for `align-items`.', values: ['center', 'start', 'end', 'stretch', 'baseline'] },
};
const V = {
  display: ['flex', 'grid', 'block', 'inline-block', 'inline-flex', 'none', 'contents'],
  position: ['relative', 'absolute', 'fixed', 'sticky', 'static'],
  overflow: ['hidden', 'auto', 'scroll', 'visible', 'clip'],
  'flex-direction': ['row', 'column', 'row-reverse', 'column-reverse'],
  'justify-content': ['center', 'flex-start', 'flex-end', 'space-between', 'space-around', 'space-evenly'],
  'align-items': ['center', 'flex-start', 'flex-end', 'stretch', 'baseline'],
  'align-self': ['center', 'flex-start', 'flex-end', 'stretch', 'auto'],
  'text-align': ['left', 'center', 'right', 'start', 'end', 'justify'],
  'font-weight': ['400', '500', '600', '700', 'bold', 'normal'],
  'font-style': ['italic', 'normal'],
  'text-decoration': ['none', 'underline', 'line-through'],
  'white-space': ['nowrap', 'normal', 'pre', 'pre-wrap'],
  'text-overflow': ['ellipsis', 'clip'],
  cursor: ['pointer', 'default', 'text', 'grab', 'not-allowed', 'col-resize', 'row-resize'],
  'pointer-events': ['none', 'auto'],
  'user-select': ['none', 'text', 'all'],
  'box-sizing': ['border-box', 'content-box'],
  visibility: ['visible', 'hidden'],
  'flex-wrap': ['wrap', 'nowrap'],
  'object-fit': ['cover', 'contain', 'fill'],
  'word-break': ['break-word', 'break-all', 'normal'],
  resize: ['none', 'both', 'vertical', 'horizontal'],
  'backdrop-filter': ['blur(20px)'],
  transition: ['all 0.2s ease', 'background 0.15s ease', 'opacity 0.2s ease', 'transform 0.2s ease'],
  animation: [],
};
export const CSS_PROPS = [
  'display', 'position', 'top', 'right', 'bottom', 'left', 'inset', 'z-index', 'width', 'height', 'min-width', 'min-height', 'max-width', 'max-height',
  'margin', 'margin-top', 'margin-right', 'margin-bottom', 'margin-left', 'padding', 'padding-top', 'padding-right', 'padding-bottom', 'padding-left',
  'gap', 'row-gap', 'column-gap', 'flex', 'flex-direction', 'flex-wrap', 'flex-grow', 'flex-shrink', 'flex-basis', 'justify-content', 'align-items', 'align-self', 'align-content', 'order',
  'grid-template-columns', 'grid-template-rows', 'grid-column', 'grid-row', 'place-items',
  'color', 'background', 'background-color', 'background-image', 'opacity', 'border', 'border-top', 'border-right', 'border-bottom', 'border-left', 'border-color', 'border-width', 'border-radius', 'outline', 'outline-offset', 'box-shadow',
  'font', 'font-family', 'font-size', 'font-weight', 'font-style', 'line-height', 'letter-spacing', 'text-align', 'text-decoration', 'text-transform', 'text-overflow', 'white-space', 'word-break',
  'overflow', 'overflow-x', 'overflow-y', 'cursor', 'pointer-events', 'user-select', 'box-sizing', 'visibility', 'object-fit', 'resize',
  'transform', 'transform-origin', 'transition', 'animation', 'filter', 'backdrop-filter', 'content', 'accent-color', 'caret-color', 'scroll-behavior', 'overscroll-behavior',
];
export const cssValues = (prop) => FOAR_PROPS[prop]?.values ?? V[prop] ?? [];
export const isCssProp = (p) => CSS_PROPS.includes(p) || p in FOAR_PROPS;

/** Snippets offered at the start of a line, by where the caret is. */
export const SNIPPETS = {
  top: [
    ['view', 'view ${1:Name} {\n    state ${2:Idle} {\n        render {\n            $0\n        }\n    }\n}', 'A view with one state'],
    ['enum', 'enum ${1:Name} {\n    ${2:First},\n    ${3:Second},\n}', 'A closed set of named values'],
    ['view (with params)', 'view ${1:Name}(${2:label}: ${3:String}) {\n    state ${4:Idle} {\n        render {\n            $0\n        }\n    }\n}', 'A view that takes parameters'],
    ['data', 'data ${1:Name} {\n    id: String,\n    $0\n}', 'A data type'],
    ['style', 'style ${1:Name} {\n    $0\n}', 'A named style'],
    ['theme', 'theme {\n    --${1:accent}: ${2:#2c3b34};\n    @dark { --$1: ${3:#9fd3b5}; }\n}', 'Design tokens with a dark variant'],
    ['import', 'import "${1:components/Name}"', 'Make another file part of the program'],
    ['@keyframes', '@keyframes ${1:name} {\n    from { $2 }\n    to { $0 }\n}', 'A CSS animation'],
    ['css', 'css {\n    $0\n}', 'Raw CSS'],
  ],
  view: [
    ['store', 'store ${1:name}: ${2:String} = ${3:""};', 'View data'],
    ['let', 'let ${1:name} = ${2:expression};', 'A derived value, recomputed on every update'],
    ['state', 'state ${1:Name} {\n    render {\n        $0\n    }\n}', 'A state'],
    ['style', 'style {\n    $0\n}', 'Styles for the view’s host element'],
  ],
  state: [
    ['render', 'render {\n    $0\n}', 'What this state shows'],
    ['effect', 'effect ${1:Name}(${2}) {\n    $0\n}', 'Handles an event'],
    ['on_exit', 'on_exit {\n    transition ${1:State};\n}', 'After an async transition resolves'],
  ],
  effect: [
    ['transition', 'transition ${1:State};', 'Go to another state'],
    ['emit', 'emit ${1:event}(${2});', 'Send an event to the parent'],
    ['let', 'let ${1:name} = ${2:value};', 'Local variable'],
    ['if', 'if ${1:condition} {\n    $0\n}', 'Conditional'],
    ['match', 'match ${1:value} {\n    ${2:pattern} => $0,\n    _ => {}\n}', 'Pick one arm by pattern (exhaustive)'],
    ['for', 'for ${1:item} in ${2:items} {\n    $0\n}', 'Loop over a list or a range (0..n)'],
    ['if let', 'if let Some(${1:value}) = ${2:maybe} {\n    $0\n}', 'Run when a value is present'],
  ],
};
