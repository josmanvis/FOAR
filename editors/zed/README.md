# FOAR Language Support for Zed

Syntax highlighting, bracket matching, auto-indentation, code outline, and text objects for `.foar` files in [Zed](https://zed.dev/), backed by the Tree-sitter grammar in [`editors/tree-sitter-foar`](../tree-sitter-foar).

## Features

- **Full FOAR syntax highlighting** (`highlights.scm`):
  - Top-level declarations (`import`, `data`, `enum`, `extern async fn`, `view`)
  - Explicit state machines (`initial state`, `terminal state`, `state`, `render`, `effect`, `on_enter`, `on_exit`, `transition`, `spawn`, `emit`, `emits`)
  - Built-in widgets (`Text`, `Button`, `Input`, `Checkbox`, `Row`, `Column`, `Spinner`, `List`), custom sub-views, named props, and event bindings (`-> on_click(Handler)`)
  - Modal `style { ... }` and `.style({ ... })` blocks with CSS properties, units (`16px`, `0.2s`), hex colors (`#007bff`), pseudo-selectors (`@hover`, `@focus`, `@active`), CSS functions, and conditional expressions (`item.completed ? line-through : none;`)
  - Interpolated strings (`"Current count: {count}"`) and escape sequences
- **Code Outline** (`outline.scm`): navigate `data`, `enum`, `extern fn`, `view`, `store`, `computed`, `state`, `render`, `effect`, `on_enter`, and `on_exit` symbols in Zed's outline panel.
- **Brackets, Auto-Indent, Overrides, and Text Objects** (`brackets.scm`, `indents.scm`, `overrides.scm`, `textobjects.scm`).

## Local Install (Works Immediately, Before Pushing)

Run the install script from the repository root to compile `editors/zed/grammars/foar.wasm` (using `wasi-sdk`, matching Zed's extension builder) and symlink the extension into Zed's installed extensions directory:

```bash
./editors/zed/install.sh
```

Zed watches its extensions directory and reloads automatically — open any `.foar` file (e.g., `examples/TodoApp.foar` or `examples/StrictCounter.foar`) to see highlighting immediately.

If you already have `wasi-sdk` installed, you can point to it via `WASI_SDK_PATH`:

```bash
WASI_SDK_PATH=/path/to/wasi-sdk ./editors/zed/install.sh
```

## Installing via Zed's `Install Dev Extension`

Once the `editors/tree-sitter-foar` grammar is pushed to the repository configured in `extension.toml` (updating `rev` if pinning to a specific commit):

1. Open Zed and run **`zed: install dev extension`** from the Command Palette (`Cmd+Shift+P` / `Ctrl+Shift+P`).
2. Select the `editors/zed` directory.

## Updating the Grammar

After editing `editors/tree-sitter-foar/grammar.js`:

```bash
cd editors/tree-sitter-foar
npx tree-sitter-cli generate --abi 14
npx tree-sitter-cli test
cd ../..
./editors/zed/install.sh
```
