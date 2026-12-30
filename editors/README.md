# FOAR Editor Support

Syntax highlighting, filetype associations, and Tree-sitter grammar support for `.foar` files.

## Quick Install (All Detected Editors)

```bash
./editors/install-all.sh
```

This installs and sets FOAR as the default syntax highlighting for `.foar` files in Zed, VS Code, Cursor, Windsurf, Vim, and Neovim when present on your machine.

## Included Packages

| Editor | Path | Notes |
| :--- | :--- | :--- |
| **Zed** | [`editors/zed/`](zed/) | Tree-sitter extension (`highlights`, `brackets`, `indents`, `outline`, `overrides`, `textobjects`). Run `./editors/zed/install.sh` or `zed: install dev extension`. |
| **VS Code / Cursor / Windsurf** | [`editors/vscode/`](vscode/) | TextMate grammar (`foar.tmLanguage.json`) + bracket/comment config. Symlink into `~/.vscode/extensions/foar-language` (or `~/.cursor/extensions/foar-language`). |
| **Vim / Neovim** | [`editors/vim/`](vim/) | Native Vim package (`ftdetect/foar.vim` + `syntax/foar.vim`). Symlink into `~/.vim/pack/foar/start/foar`. |
| **Tree-sitter (Helix, Neovim Treesitter, Emacs, etc.)** | [`editors/tree-sitter-foar/`](tree-sitter-foar/) | Standalone Tree-sitter grammar (`grammar.js`, generated `src/parser.c`, `queries/highlights.scm`, corpus tests). |
| **JetBrains / Android Studio** | [`editors/vscode/`](vscode/) | Add `editors/vscode` under *Settings → Editor → TextMate Bundles* to highlight `.foar` files natively. |

## Workspace Defaults

This repository also includes workspace defaults so `.foar` opens with FOAR syntax and 4-space indentation automatically:

- `.zed/settings.json` (`"file_types": { "FOAR": ["foar"] }`)
- `.vscode/settings.json` (`"files.associations": { "*.foar": "foar" }`)
- `.editorconfig` (`[*.foar]`)
