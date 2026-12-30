const fs = require("fs");
const os = require("os");
const path = require("path");
const vscode = require("vscode");

let client = null;
let languageClientModule = null;

function isExecutableFile(filePath) {
  try {
    const stat = fs.statSync(filePath);
    if (!stat.isFile()) {
      return false;
    }
    if (process.platform !== "win32") {
      fs.accessSync(filePath, fs.constants.X_OK);
    }
    return true;
  } catch {
    return false;
  }
}

function expandHomeDir(rawPath) {
  if (rawPath === "~") {
    return os.homedir();
  }
  if (rawPath.startsWith("~/") || rawPath.startsWith("~\\")) {
    return path.join(os.homedir(), rawPath.slice(2));
  }
  return rawPath;
}

function safeRealpath(targetPath) {
  try {
    return fs.realpathSync(targetPath);
  } catch {
    return targetPath;
  }
}

function findInTargetAncestors(startDir, exeName) {
  let dir = path.resolve(startDir);
  while (true) {
    for (const profile of ["release", "debug"]) {
      const candidate = path.join(dir, "target", profile, exeName);
      if (isExecutableFile(candidate)) {
        return candidate;
      }
    }
    const parent = path.dirname(dir);
    if (parent === dir) {
      return null;
    }
    dir = parent;
  }
}

function findInPath(commandName) {
  const pathEnv = process.env.PATH || "";
  const hasExt = path.extname(commandName).length > 0;
  const exts =
    process.platform === "win32" && !hasExt
      ? (process.env.PATHEXT || ".EXE;.CMD;.BAT;.COM")
          .split(";")
          .filter(Boolean)
      : [""];

  for (const rawDir of pathEnv.split(path.delimiter)) {
    const dir = rawDir.trim().replace(/^"(.*)"$/, "$1");
    if (!dir) {
      continue;
    }
    for (const ext of exts) {
      const candidate = path.join(dir, commandName + ext);
      if (isExecutableFile(candidate)) {
        return candidate;
      }
    }
  }
  return null;
}

function resolveServerPath(context) {
  const exeName = process.platform === "win32" ? "kiseki-lsp.exe" : "kiseki-lsp";
  const folders = vscode.workspace.workspaceFolders || [];

  const configPath = vscode.workspace.getConfiguration("kiseki").get("lspPath");
  if (typeof configPath === "string" && configPath.trim().length > 0) {
    const expanded = expandHomeDir(configPath.trim());
    if (path.isAbsolute(expanded)) {
      return isExecutableFile(expanded)
        ? { status: "found", path: expanded }
        : { status: "missing_configured", configuredPath: configPath.trim() };
    }
    if (expanded.includes("/") || expanded.includes("\\")) {
      for (const folder of folders) {
        const candidate = path.resolve(folder.uri.fsPath, expanded);
        if (isExecutableFile(candidate)) {
          return { status: "found", path: candidate };
        }
      }
      return { status: "missing_configured", configuredPath: configPath.trim() };
    }
    const fromPath = findInPath(expanded);
    return fromPath
      ? { status: "found", path: fromPath }
      : { status: "missing_configured", configuredPath: configPath.trim() };
  }

  for (const folder of folders) {
    const found = findInTargetAncestors(folder.uri.fsPath, exeName);
    if (found) {
      return { status: "found", path: found };
    }
  }

  const realExtPath = safeRealpath(context.extensionPath);
  const bundled = path.join(realExtPath, "bin", exeName);
  if (isExecutableFile(bundled)) {
    return { status: "found", path: bundled };
  }
  const fromExtAncestors = findInTargetAncestors(realExtPath, exeName);
  if (fromExtAncestors) {
    return { status: "found", path: fromExtAncestors };
  }

  const cargoHome = process.env.CARGO_HOME || path.join(os.homedir(), ".cargo");
  const cargoBin = path.join(cargoHome, "bin", exeName);
  if (isExecutableFile(cargoBin)) {
    return { status: "found", path: cargoBin };
  }

  const fromPath = findInPath(exeName);
  if (fromPath) {
    return { status: "found", path: fromPath };
  }

  return { status: "not_found" };
}

function showMissingBinaryWarning(message) {
  vscode.window
    .showWarningMessage(message, "Open Settings")
    .then((selection) => {
      if (selection === "Open Settings") {
        vscode.commands.executeCommand(
          "workbench.action.openSettings",
          "kiseki.lspPath"
        );
      }
    });
}

async function stopClient() {
  const current = client;
  client = null;
  if (!current) {
    return;
  }
  try {
    await current.stop();
  } catch {
    // Ignore stop errors if the server never finished starting.
  }
}

async function startClient(context) {
  if (!languageClientModule) {
    return;
  }

  await stopClient();

  const resolved = resolveServerPath(context);
  if (resolved.status === "missing_configured") {
    showMissingBinaryWarning(
      `Kiseki LSP binary not found at configured kiseki.lspPath: "${resolved.configuredPath}".`
    );
    return;
  }
  if (resolved.status === "not_found") {
    showMissingBinaryWarning(
      'kiseki-lsp binary not found. Syntax highlighting and snippets remain active; build with "cargo build -p kiseki-lsp", install to PATH / ~/.cargo/bin, or configure "kiseki.lspPath".'
    );
    return;
  }

  const { LanguageClient, TransportKind } = languageClientModule;

  const serverOptions = {
    command: resolved.path,
    transport: TransportKind.stdio,
  };

  const clientOptions = {
    documentSelector: [
      { scheme: "file", language: "dmk" },
      { scheme: "file", language: "kiseki-world" },
    ],
  };

  const nextClient = new LanguageClient(
    "kiseki-lsp",
    "Kiseki Language Server",
    serverOptions,
    clientOptions
  );
  client = nextClient;

  try {
    await nextClient.start();
  } catch (err) {
    if (client === nextClient) {
      client = null;
    }
    const detail = err instanceof Error ? err.message : String(err);
    showMissingBinaryWarning(
      `Failed to start kiseki-lsp (${resolved.path}): ${detail}`
    );
  }
}

function activate(context) {
  try {
    languageClientModule = require("vscode-languageclient/node");
  } catch {
    // Syntax highlighting and snippets still work even before `npm install`.
    return;
  }

  context.subscriptions.push(
    vscode.commands.registerCommand("kiseki.restartLsp", () =>
      startClient(context)
    ),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration("kiseki.lspPath")) {
        void startClient(context);
      }
    }),
    {
      dispose: () => {
        void stopClient();
      },
    }
  );

  void startClient(context);
}

function deactivate() {
  return stopClient();
}

module.exports = { activate, deactivate };
