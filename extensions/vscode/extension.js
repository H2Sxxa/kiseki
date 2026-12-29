const fs = require("fs");
const path = require("path");
const vscode = require("vscode");

let client = null;

function resolveServerPath() {
  const configPath = vscode.workspace.getConfiguration("kiseki").get("lspPath");
  if (configPath && configPath.trim().length > 0) {
    return configPath.trim();
  }

  const exeName = process.platform === "win32" ? "kiseki-lsp.exe" : "kiseki-lsp";
  const folders = vscode.workspace.workspaceFolders || [];
  for (const folder of folders) {
    for (const profile of ["release", "debug"]) {
      const candidate = path.join(folder.uri.fsPath, "target", profile, exeName);
      if (fs.existsSync(candidate)) {
        return candidate;
      }
    }
  }
  return exeName;
}

function activate(context) {
  let languageClientModule;
  try {
    languageClientModule = require("vscode-languageclient/node");
  } catch {
    // Syntax highlighting and snippets still work even before `npm install`.
    return;
  }

  const { LanguageClient, TransportKind } = languageClientModule;
  const serverPath = resolveServerPath();

  const serverOptions = {
    command: serverPath,
    transport: TransportKind.stdio,
  };

  const clientOptions = {
    documentSelector: [
      { scheme: "file", language: "dmk" },
      { scheme: "file", language: "kiseki-world" },
    ],
  };

  client = new LanguageClient(
    "kiseki-lsp",
    "Kiseki Language Server",
    serverOptions,
    clientOptions
  );

  client.start();
  context.subscriptions.push({
    dispose: () => {
      if (client) {
        client.stop();
      }
    },
  });
}

function deactivate() {
  if (!client) {
    return undefined;
  }
  return client.stop();
}

module.exports = { activate, deactivate };
