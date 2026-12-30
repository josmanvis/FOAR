# FOAR guide

FOAR is a language for user interfaces in which **every component is an
explicit state machine**. You write views, their states, and the effects that
move between them; a Rust compiler (native or WebAssembly) turns that into a
small retained-DOM runtime that updates the page by touching only what
changed.

This guide takes you from a counter to a multi-file app in about fifteen
minutes. Everything here runs in the [playground](https://josmanvis.github.io/FOAR/playground/), so you can
follow along without installing anything. To work locally:

```sh
curl -fsSL https://josmanvis.github.io/FOAR/install.sh | sh   # Windows: irm https://josmanvis.github.io/FOAR/install.ps1 | iex
foar init my-app && cd my-app && foar dev
```

- [Language reference](./language.md): every construct, in detail.
- [Tooling](./tooling.md): the CLI, the playground, dev servers.
- [Why FOAR](./why.md): the design, and how it compares.

## Your first view

```foar
view Counter {
    store count: i32 = 0;

    state Ready {
        render {
            Text("Clicked {count} times")
            Button("Click me") -> on_click(Bump)
        }
        effect Bump() { count += 1; }
    }
}
```

A **view** is a component. It has:

- **stores**: its data (`store count: i32 = 0;`), kept across renders;
- **states**: what it can be doing. Each state has a `render` block (what to
  show) and **effects** (what happens on events). The first state is the
  initial one.

`Button(...) -> on_click(Bump)` connects an event to an effect of the current
state. `"Clicked {count} times"` interpolates. When an effect changes a store,
FOAR re-evaluates the bindings that read it and writes only the values that
changed: the `Text` node is updated in place, the button is never re-created.

## States instead of flags

Most UI bugs come from flags that disagree: `isLoading` and `isError` both
true, an edit box that shows while the item is being deleted. In FOAR a view is
in exactly one state, and each state says what it shows:

```foar
view Profile {
    store name: String = "Ada";
    store draft: String = "";

    state Viewing {
        render {
            Text(name).style({ font-size: 20px; })
            Button("Edit") -> on_click(Edit)
        }
        effect Edit() {
            draft = name;
            transition Editing;
        }
    }

    state Editing {
        render {
            Input(value: draft, label: "Display name", autofocus: true) -> on_input(Type) -> on_enter(Save)
            Button("Save") -> on_click(Save)
            Button("Cancel") -> on_click(Cancel)
        }
        effect Type(text: String) { draft = text; }
        effect Save() {
            name = draft;
            transition Viewing;
        }
        effect Cancel() { transition Viewing; }
    }
}
```

`transition Editing;` moves the view to another state. Only this view's
subtree is swapped; everything around it keeps its DOM, focus and scroll.
Because effects belong to states, `Save` simply does not exist while the view
is `Viewing`: there is no "save while not editing" case to guard against.

The playground's inspector draws every view's states and transitions, and
shows which state each mounted instance is in.

## Data, lists and components

```foar
data Todo {
    id: String,
    text: String,
    done: bool,
}

view TodoList {
    store todos: Vec<Todo> = [
        Todo { id: "1", text: "Learn FOAR", done: false },
        Todo { id: "2", text: "Ship it", done: false },
    ];

    // derived values: recomputed on every update, no dependency lists
    let left = todos.filter(|t| !t.done).len();

    state Ready {
        render {
            List(todos, empty: "Nothing to do.") { todo =>
                TodoRow(todo: todo) -> on_toggle(Toggle)
            }
            Text("{left} left")
        }
        effect Toggle(id: String) {
            for t in todos {
                if t.id == id { t.done = !t.done; }
            }
        }
    }
}

view TodoRow(todo: Todo) {
    state Idle {
        render {
            Checkbox(checked: todo.done, label: todo.text) -> on_change(Flip)
            Text(todo.text)
        }
        effect Flip(on: bool) { emit toggle(todo.id); }
    }
}
```

- `data` declares a record type.
- `List(items) { item => … }` renders one block per item, **keyed by
  `item.id`**: when the list changes, rows are reused and moved, never rebuilt.
- A view with parameters (`view TodoRow(todo: Todo)`) is a component. It talks
  to its parent with `emit toggle(todo.id);`, which the parent handles with
  `-> on_toggle(Toggle)`.
- `let left = …;` is a **derived value**: it is recomputed whenever the view
  updates, so it can never go stale and needs no dependency list.

Effect code is a small, Rust-flavoured language: closures are `|t| …`,
`for x in list { … }`, `if cond { … }` without parentheses, `Some(x)` /
`None`, `items.len()`. See the [reference](./language.md#effects).

## Enums and match

`switch` statements in most languages fall through by default, and nothing
tells you when you forget a case. FOAR has **enums** and an **exhaustive
`match`**:

```foar
enum Status {
    Draft,
    Review,
    Published,
    Archived = "archived",
}

view Article {
    store status: Status = Status.Draft;

    let label = match status {
        Status.Draft => "Draft",
        Status.Review => "In review",
        Status.Published => "Live",
        Status.Archived => "Archived",
    };

    state Ready {
        render {
            Text(label)
            Match(status) {
                Draft => Button("Send for review") -> on_click(Advance),
                Review => Button("Publish") -> on_click(Advance),
                Published => Button("Archive") -> on_click(Advance),
                Archived => Text("Read-only"),
            }
        }
        effect Advance() {
            status = match status {
                Status.Draft => Status.Review,
                Status.Review => Status.Published,
                Status.Published | Status.Archived => Status.Archived,
            };
        }
    }
}
```

- `match` picks **one** arm. There is no fall-through and no `break`.
- It must be **exhaustive**: every variant of the enum (or `true` and
  `false`, or a `_` arm). Add a variant to `Status` and every `match` that
  doesn't handle it stops compiling, telling you which cases are missing.
- An arm that can never run (after `_`, or a repeated value) is an error too.
- Patterns: literals, `a | b`, ranges (`1..=9`), enum variants, and
  `name if guard`.
- `match` is a value (`let label = match …`) or a statement; in `render`,
  `Match(value) { … }` shows one arm and keeps it mounted until another wins.
- Enum values are just their names (or the value you give them, like
  `"archived"`), so they go to JSON, `localStorage` and host code as plain
  strings.

`If(cond) { … } Else If(other) { … } Else { … }` covers the simple two-way
cases in `render`.

## Typed state payloads, `spawn` & parallel regions

In FOAR 1.0, states can carry typed data directly, async calls can be scoped to a state with `spawn` (auto-cancelling stale responses if the user leaves the state), and independent sub-machines can live side-by-side in `region` blocks:

```foar
extern async fn fetch_user(id: String) -> Result<User, String>;

view UserCard(id: String) {
    initial state Loading {
        render { Spinner("Loading profile…") }
        on_enter {
            spawn fetch_user(id) {
                Ok(user) => transition Ready(user),
                Err(msg) => transition Failed(msg),
            }
        }
    }

    state Ready(user: User) {
        render {
            Heading(2, user.name)
            Text(user.bio)
        }
    }

    state Failed(message: String) {
        render {
            Text(message)
            Button("Retry") -> on_click(Retry)
        }
        effect Retry() { transition Loading; }
    }

    // Orthogonal sub-machine: independent of Loading/Ready/Failed
    region Notifications {
        initial state Muted {
            effect Toggle() { transition Live; }
        }
        state Live {
            effect Toggle() { transition Muted; }
        }
    }
}
```

- `transition Ready(user);` checks payload arity and types at compile time.
- `spawn` ties an async request to the current state with an `AbortController` and generation guard — if the state changes or the view unmounts before it resolves, the stale completion is dropped automatically.
- `foar graph app.foar` statically verifies every view and region for unreachable states, trap states, and orphan effects, and exports a Mermaid `stateDiagram-v2` diagram.

## Motion, accessibility & inline tests

- **State-edge motion (`animate` & `.morph`)**: declare Web Animations API transitions right on a view (`animate Viewing -> Editing { enter: fade-up; duration: 220ms; }`) or tag shared elements with `.morph("hero-card")` for FLIP transitions. `prefers-reduced-motion` is honored automatically.
- **Accessible by default (WCAG 2.2 AA)**: missing `alt:` on `Image`, unlabeled `Input`/`Checkbox`/`Select`, nameless icon buttons, and invalid ARIA attributes are compile errors. States can also declare an `a11y { role: "dialog"; modal: true; focus: #title; restore_focus: true; escape: Close; }` block.
- **Inline tests**: write `test "renames profile" { let app = mount(); app.click("Edit"); assert_state(app, "Editing"); }` right next to your views and run them with `foar test`.

## Styling

Style blocks are real CSS, scoped to the element and compiled into one
stylesheet at build time. Values can be expressions; only those are updated at
runtime.

```foar
theme {
    --accent: #0f4c81;
    @dark { --accent: #58a6ff; }
}

style Card {
    padding: 16px;
    border-radius: 12px;
    background: white;
    @hover { box-shadow: 0 4px 16px rgba(0, 0, 0, .1); }
    @dark { background: #1f2937; }
}

view Meter {
    store level: i32 = 30;

    style {
        layout: vertical;
        gap: 8px;
        @state Full { outline: 2px solid var(--accent); }
    }

    state Filling {
        render {
            Text("{level}%").style(Card, {
                color: level > 80 ? var(--accent) : inherit;
            })
            Button("+10") -> on_click(Fill)
        }
        effect Fill() {
            level += 10;
            if level >= 100 { transition Full; }
        }
    }
    state Full {
        render { Text("Full!").style(Card) }
    }
}
```

`theme` declares CSS variables (with a dark-mode variant), `style Name` a
reusable style, `@hover`/`@focus`/`@media`/`@dark` nest like SCSS, and
`@state Full { … }` applies while the view is in that state.

## Multiple files and packages

Real apps are split into files. The entry file's first view is the root;
other files join the program with `import`:

```foar
// app.foar
import "models"
import "components/TodoRow"
import "./theme.foar"
import "@ui/Badge"       // resolved through foar.toml [dependencies]
```

Views, data types, enums, `extern fn` declarations and styles are global by
name. An import says that a file (or `@package` module declared in `foar.toml`)
is part of the program. Errors point at the right file and line. Look at the
[todo](../examples/todo), [orders](../examples/orders),
[router](../examples/router), and [notes-on-foar](../examples/notes-on-foar)
examples.

## Routing

Declare routes right in `render` with `Router`, `Route`, and `Link`:

```foar
view App {
    state Ready {
        render {
            Column {
                Row {
                    Link("/", "Overview")
                    Link("/orders/42", "Order 42")
                }
                Router {
                    Route("/") { Text("Home") }
                    Route("/orders/:id") { params => OrderDetail(id: params.id) }
                    Route("*") { Text("Not found: {route.path}") }
                }
            }
        }
        effect OpenOrder(id: String) { navigate("/orders/{id}"); }
    }
}
```

`Link` renders a real `<a href>` with `aria-current="page"` when active,
`route` exposes `{ path, params, query, hash }` everywhere, and staying on the
same `Route` updates `params` in place without remounting its view.

## Slots, Portals, Lifecycle & Error Boundaries

Build reusable layout components with `Slot()` / `Slot(name: "header")`, mount
modals outside the layout tree with `Portal`, hook into `on_enter` / `on_unmount`,
and isolate runtime or SSR errors with `Catch { … } Fallback { err => … }`:

```foar
enum LoadState<T> { Idle, Loading, Ready(T), Failed(String) }

view Card(title: String) {
    state Open {
        render {
            Column {
                Row { Slot(name: "header") { Text(title) } }
                Slot()
            }
        }
    }
}
```

See the [Fleet Console (`router`)](../examples/router) example for a live app
combining `Router`, `Slot()`, `Portal`, generic `ProbeState<i32>`, `on_enter`,
and `Catch`/`Fallback`.

## Typed host code and SSR

Declare JavaScript host bindings with `extern fn` so the compiler checks every
call's argument count, argument types, and return type:

```foar
extern fn load_notes() -> Vec<Note>;
extern fn api_save(count: i32) -> Promise<bool>;

view Notes {
    store notes: Vec<Note> = load_notes();

    state Idle {
        render { Button("Save") -> on_click(Save) }
        effect Save() { api_save(notes.len()) -> transition(Saving); }
    }
    state Saving {
        render { Spinner("Saving…") }
        on_exit { transition Idle; }
    }
}
```

`api(args) -> transition(State);` moves to `State` right away, calls the async
function, and runs that state's `on_exit` when it settles. Loading states are
states, not flags.

Build with `foar build app.foar --format js -o dist/app.js` (or `--format webcomponent`, `--format react`, `--target canvas`, or the Vite HMR plugin in `integrations/vite-plugin-foar.js`), then mount on the client or render on the server (sync, async loaders, or streaming `ReadableStream`) and hydrate in place with wrapperless DOM (comment-anchor ranges, with automatic CSS-aware wrapper preservation for v0.5 stylesheets):

```js
// Server (Node / Deno / Bun / Edge): sync, async loaders, or streaming
import { renderToString, renderToStringAsync, renderToStream } from './dist/app.js';
const { html, head } = await renderToStringAsync({ url: req.url, bindings: { load_notes, api_save } });
// Or stream progressively: const stream = renderToStream({ url: req.url, loaders });

// Client (adopts server DOM nodes with zero elements recreated)
import { hydrate } from './dist/app.js';
hydrate(document.getElementById('app'), { bindings: { load_notes, api_save } });
```

## Where next

- Open the [playground](https://josmanvis.github.io/FOAR/playground/). It has completions, hover docs,
  errors as you type, go to definition, rename and a formatter.
- Read the [language reference](./language.md).
- Read [why FOAR is built this way](./why.md).
