# Kiseki DMK VS Code Extension

Provides TextMate syntax highlighting, code snippets, and `kiseki-lsp` integration
(live compile-time Lipschitz diagnostics, shot-name completion, hover bounds, and go-to-definition)
for `.dmk` files.

## Quick Setup

1. Build the Rust language server from the workspace root:
   ```powershell
   cargo build -p kiseki-lsp
   ```
2. Install the VS Code LSP client dependency inside `extensions/vscode`:
   ```powershell
   cd extensions/vscode
   npm install
   ```
3. Load the extension in VS Code (press `F5` from `extensions/vscode`, or copy/symlink `extensions/vscode` into `~/.vscode/extensions/kiseki-dmk`).

> Even without Step 2 (`npm install`), syntax highlighting and snippets work immediately.
