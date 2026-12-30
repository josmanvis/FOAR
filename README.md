<p align="center">
  <a href="https://josmanvis.github.io/FOAR/">
    <img src="web/assets/brand-banner.svg" width="100%" alt="FOAR — Interfaces are state machines. Write them that way.">
  </a>
</p>

<p align="center">
  <a href="https://josmanvis.github.io/FOAR/"><strong>Website</strong></a> &nbsp;·&nbsp;
  <a href="https://josmanvis.github.io/FOAR/playground/"><strong>Browser Playground</strong></a> &nbsp;·&nbsp;
  <a href="https://josmanvis.github.io/FOAR/docs/"><strong>15-Min Guide</strong></a> &nbsp;·&nbsp;
  <a href="https://josmanvis.github.io/FOAR/docs/language.html"><strong>Language Reference</strong></a> &nbsp;·&nbsp;
  <a href="https://josmanvis.github.io/FOAR/docs/tooling.html"><strong>Tooling</strong></a> &nbsp;·&nbsp;
  <a href="https://josmanvis.github.io/FOAR/docs/why.html"><strong>Why FOAR</strong></a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/release-v1.0.1-f5b841?style=flat-square&labelColor=18221e" alt="Release v1.0.1">
  <img src="https://img.shields.io/badge/runtime-34%20KB%20gzip-2f7d4f?style=flat-square&labelColor=18221e" alt="34 KB gzipped runtime">
  <img src="https://img.shields.io/badge/wasm%20compiler-228%20KB%20gzip-31423b?style=flat-square&labelColor=18221e" alt="228 KB gzipped WASM compiler">
  <img src="https://img.shields.io/badge/license-MIT-31423b?style=flat-square&labelColor=18221e" alt="MIT License">
</p>

---

**FOAR** is a statically typed UI language built in Rust where **every component is an explicit state machine**.

Instead of reconstructing UI states from scattered boolean flags (`isLoading && !isError && isEditing`), you declare each state, what it renders, and which events it accepts. One Rust compiler (native + 228 KB WebAssembly) verifies every state transition, exhaustive `match`, host call, and WCAG 2.2 AA rule — compiling to a **34 KB wrapperless retained-DOM runtime** with zero virtual DOM.

```rust
enum Status { Draft, Review, Published }

view Article {
    store status: Status = Status.Draft;
    store title: String = "Untitled";

    initial state Viewing {
        render {
            Heading(2, title)
            Match(status) {
                Draft     => Button("Send for review") -> on_click(Advance),
                Review    => Button("Publish")         -> on_click(Advance),
                Published => Text("Live ✓"),
            }
            Button("Rename") -> on_click(Rename)
        }
        effect Advance() {
            status = match status {
                Status.Draft => Status.Review,
                Status.Review | Status.Published => Status.Published,
            };
        }
        effect Rename() { transition Editing; }
    }

    state Editing {
        render {
            Input(value: title, label: "Article title", autofocus: true)
                -> on_input(Type)
                -> on_enter(Done)
        }
        effect Type(text: String) { title = text; }
        effect Done() { transition Viewing; }
    }
}
```

Add a fourth `Status` variant and every `match` stops compiling until it is handled:

```text
article.foar:10:13: This match doesn't handle Status.Archived (add an arm for it or `_ => …`)
```

---

## Highlights

| Pillar | What ships in FOAR 1.0 |
| :--- | :--- |
| **Explicit State Machines** | Typed state payloads (`state Ready(user: User)`), structured `spawn` async cancellation, parallel `region` sub-machines, `on_interval` / `subscribe`, and compile-time FSM verification (`foar graph` → Mermaid `stateDiagram-v2`). |
| **Exhaustive Types & Match** | Tagged-union ADTs (`enum LoadState<T>`), generic `data<T>` / `view<T>`, pure `fn`, shared reactive `context` stores, derived `let`s without dependency lists, and type-checked `extern async fn` host bindings. |
| **Wrapperless Retained DOM** | Zero virtual DOM. `If`, `Match`, `Slot`, `Catch`, `Router`, and plain `List` render via comment anchors with zero extra wrapper `<div>`s (plus automatic v0.5 CSS compatibility), full HTML5/Table/SVG primitives, and built-in `VirtualList`. |
| **Accessible by Default** | WCAG 2.2 AA & WAI-ARIA 1.2 enforced at compile time (missing `alt:`, unlabeled inputs, nameless icon buttons, heading skips, contrast lints) plus state-level `a11y { … }`, modal `Dialog`, and `announce()`. |
| **Motion & Styling** | Scoped CSS with themes, dark mode, `@state` selectors, state-edge WAAPI transitions (`animate A -> B`), and shared-element `.morph(id)` FLIP transitions honoring `prefers-reduced-motion`. |
| **Full-Stack Web & Multi-Target** | Built-in `Router` / `Route` / `Link`, reactive `Portal`, `Catch`/`Fallback`, zero-DOM streaming SSR (`renderToString`, `renderToStream`), zero-recreation `hydrate` & `Island`s, plus `--format js|webcomponent|react`, `--target canvas`, and `foar typegen` (`.d.ts`). |
| **Batteries-Included Tooling** | One 1.5 MB binary: `foar dev` (live FSM inspector), `foar test`, `foar fmt`, `foar check --strict`, `foar lsp`, SHA-256 `foar.lock` packages, Vite HMR + Source Map v3 plugin, and VS Code / Zed / Vim / Tree-sitter support. |

---

## Install

**macOS & Linux**

```sh
curl -fsSL https://josmanvis.github.io/FOAR/install.sh | sh
```

**Windows (PowerShell)**

```powershell
irm https://josmanvis.github.io/FOAR/install.ps1 | iex
```

One prebuilt binary (`x64` & `arm64`) — verifies SHA-256 and puts `foar` on your `PATH`. Run `foar upgrade` to update, or download directly from [Releases](https://github.com/josmanvis/FOAR/releases). No install required to try the [browser playground](https://josmanvis.github.io/FOAR/playground/).

---

## Quick Start

```sh
foar init my-app && cd my-app
foar dev                       # http://localhost:5173 — live reload + FSM inspector
foar build                     # dist/: index.html, app.js, foar-runtime.js
```

More CLI workflows (see [Tooling](docs/tooling.md)):

```sh
foar check --strict app.foar                                # typecheck + FSM + WCAG lints
foar graph app.foar --format mermaid                        # export stateDiagram-v2
foar test app.foar                                          # run inline test blocks
foar typegen app.foar -o app.d.ts                           # generate TypeScript declarations
foar build app.foar --format webcomponent --tag x-app       # or --format react / --target canvas
```

Mount a compiled bundle from JavaScript with typed host bindings:

```js
import { mount } from './dist/app.js';

mount(document.getElementById('app'), {
  bindings: { save_note: async (note) => { /* … */ } },
});
```

---

## Documentation

| Document | Description |
| :--- | :--- |
| [Guide](docs/guide.md) | From a counter to a multi-file app with `spawn`, regions, motion, and SSR in 15 minutes |
| [Language Reference](docs/language.md) | Views, states, render, effects, enums, `match`, styles, i18n, and runtime API |
| [Tooling](docs/tooling.md) | CLI commands, browser playground shortcuts, Vite HMR, LSP, and editor extensions |
| [Why FOAR](docs/why.md) | Architecture, framework comparisons, and candid trade-offs |
| [Examples](examples/README.md) | `starter`, `counter`, `todo`, `orders`, `router`, and 26-file `notes-on-foar` |
| [Changelog](CHANGELOG.md) | Release notes and version history |

---

## Build from Source

```sh
git clone https://github.com/josmanvis/FOAR && cd FOAR
cargo build --release          # target/release/foar
pnpm install && pnpm dev       # website + playground on http://localhost:3000
```

```sh
pnpm test          # Rust compiler + runtime, LSP, Vite & lockfile test suites
pnpm bench         # interaction benchmark on the 2,000-row TodoApp
pnpm build:wasm    # web/foar.wasm (requires: rustup target add wasm32-unknown-unknown)
pnpm build:site    # static website in _site/ (deployed to GitHub Pages)
```

<details>
<summary><strong>Repository layout</strong></summary>

```text
src/                 Rust compiler (lexer, parser, zero-regex transpiler, typecheck, FSM verifier, WCAG, codegen, typegen, test runner, LSP, CLI, WASM)
web/foar-runtime.js  Wrapperless DOM + SSR + streaming + islands runtime (~34 KB gzipped, zero deps)
web/foar-compiler.js Browser WASM compiler bridge (228 KB gzipped WASM)
web/index.html       Landing page; docs/*.md are compiled into it via scripts/site.mjs
web/playground/      Browser IDE: workbench/, language/, and standalone app runner
integrations/        Vite plugin with Source Map v3 & state+context preserving HMR
editors/             VS Code extension, Zed extension, Vim syntax, Tree-sitter grammar & install-all.sh
examples/            Self-contained example projects
test/ · bench/       Test suites & interaction benchmarks
```

</details>

## License

[MIT](LICENSE)
