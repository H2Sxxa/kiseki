import { batch, Picker, platform, signal } from "nsh";
import { t } from "nsh/i18n";
import { dismissToast, reportStorageError, showToast } from "./toastStore";
import { KisekiStudio } from "kiseki-studio-native";
import {
  applyInitialPreferences,
  editorAutoSave,
  navigateTo,
  setEditorOpen,
  setPlayerOpen,
} from "./preferencesStore";
import {
  DEFAULT_SNAPSHOT,
  type ActiveLine,
  type CompileDiag,
  type EntityPose,
  type FileSummary,
  type RenderStyle,
  type ReplayMarker,
  type StudioSnapshot,
  type StudioTelemetry,
  type WorldBindingKind,
} from "./types";

function readSnapshot(): StudioSnapshot {
  try {
    const parsed = JSON.parse(
      KisekiStudio.snapshotJson(),
    ) as Partial<StudioSnapshot>;
    return { ...DEFAULT_SNAPSHOT, ...parsed };
  } catch {
    return DEFAULT_SNAPSHOT;
  }
}

function readTelemetry(): StudioTelemetry | null {
  try {
    const parsed = JSON.parse(
      KisekiStudio.telemetryJson(),
    ) as Partial<StudioTelemetry>;
    if (typeof parsed.revision !== "number") return null;
    return parsed as StudioTelemetry;
  } catch {
    return null;
  }
}

const _initial = readSnapshot();
let _lastRevision = _initial.revision;
const pendingSaves = new Map<string, ReturnType<typeof setTimeout>>();
let _tickerStarted = false;

// Full snapshot mirror (only refreshed on workspace/config changes or explicit refresh)
const _snap = signal<StudioSnapshot>(_initial);

// Low-frequency workspace & settings signals
const _hasWorkspace = signal<boolean>(_initial.hasWorkspace);
const _isDemoWorkspace = signal<boolean>(_initial.isDemoWorkspace);
const _workspaceName = signal<string>(_initial.workspaceName);
const _workspacePath = signal<string>(_initial.workspacePath);
const _recentWorkspaces = signal(_initial.recentWorkspaces);
const _worldName = signal<string>(_initial.worldName);
const _files = signal<FileSummary[]>(_initial.files);
const _assets = signal<string[]>(_initial.assets);
const _dirs = signal<string[]>(_initial.dirs);
const _activeFile = signal<number>(_initial.activeFile);
const _activeDmk = signal<number>(_initial.activeDmk);
const _activeWorld = signal<number>(_initial.activeWorld);
const _activeShader = signal<number>(_initial.activeShader);
const _worldBinding = signal<WorldBindingKind>(_initial.worldBinding);
const _source = signal<string>(_initial.source);
const _diagnostics = signal<CompileDiag[]>(_initial.diagnostics);
const _replayMarkers = signal<ReplayMarker[]>(_initial.replayMarkers);
const _kirVersion = signal<string>(_initial.kirVersion);
const _replayEvents = signal<number>(_initial.replayEvents);
const _accelerationMode = signal(_initial.accelerationMode);
const _rendererStatus = signal(_initial.rendererStatus);
const _renderStyle = signal<RenderStyle>(_initial.renderStyle);
const _autoOrbit = signal<boolean>(_initial.autoOrbit);
const _showGrid = signal<boolean>(_initial.showGrid);
const _showEmitter = signal<boolean>(_initial.showEmitter);
const _showTarget = signal<boolean>(_initial.showTarget);
const _showTerrain = signal<boolean>(_initial.showTerrain);
const _playbackSpeed = signal<number>(_initial.playbackSpeed);
const savedPath = signal("");
const pendingCompile = signal(false);
const syntaxVersion = signal(0);
let savedTimer: ReturnType<typeof setTimeout> | undefined;
let compileTimer: ReturnType<typeof setTimeout> | undefined;
let recoveryTimer: ReturnType<typeof setTimeout> | undefined;
let syntaxTimer: ReturnType<typeof setTimeout> | undefined;

// High-frequency 10 Hz HUD telemetry signals
const _simTime = signal<number>(_initial.simTime);
const _duration = signal<number>(_initial.duration);
const _playing = signal<boolean>(_initial.playing);
const _activeUnits = signal<number>(_initial.activeUnits);
const _wallClamped = signal<number>(_initial.wallClamped);
const _voxelCount = signal<number>(_initial.voxelCount);
const _lipschitzBound = signal<number>(_initial.lipschitzBound);
const _entities = signal<EntityPose[]>(_initial.entities);
const _activeLines = signal<ActiveLine[]>(_initial.activeLines);
const _frameTick = signal(0);

// MCP bridge signals
const _mcpEnabled = signal<boolean>(_initial.mcpEnabled);
const _mcpRunning = signal<boolean>(_initial.mcpRunning);
const _mcpPort = signal<number>(_initial.mcpPort);
const _mcpAddr = signal<string>(_initial.mcpAddr);
const _mcpError = signal<string>(_initial.mcpError);

function syncActiveLines(nextLines: ActiveLine[]) {
  const prev = _activeLines();
  const changed =
    prev.length !== nextLines.length ||
    prev.some(
      (a, i) =>
        a.line !== nextLines[i].line ||
        a.dotColor !== nextLines[i].dotColor ||
        a.activeUnits !== nextLines[i].activeUnits,
    );
  if (changed) _activeLines.set(nextLines);
}

function syncMcpFields(next: {
  mcpEnabled: boolean;
  mcpRunning: boolean;
  mcpPort: number;
  mcpAddr: string;
  mcpError: string;
}) {
  if (_mcpEnabled() !== next.mcpEnabled) _mcpEnabled.set(next.mcpEnabled);
  if (_mcpRunning() !== next.mcpRunning) _mcpRunning.set(next.mcpRunning);
  if (_mcpPort() !== next.mcpPort) _mcpPort.set(next.mcpPort);
  if (_mcpAddr() !== next.mcpAddr) _mcpAddr.set(next.mcpAddr);
  if (_mcpError() !== next.mcpError) _mcpError.set(next.mcpError);
}

function syncTelemetryFields(t: StudioTelemetry) {
  const prev = _rendererStatus();
  const next = t.rendererStatus;
  if (
    prev?.path !== next?.path ||
    prev?.device !== next?.device ||
    prev?.backend !== next?.backend ||
    prev?.computeSupported !== next?.computeSupported
  ) {
    _rendererStatus.set(next);
  }
  if (_simTime() !== t.simTime) _simTime.set(t.simTime);
  if (_duration() !== t.duration) _duration.set(t.duration);
  if (_playing() !== t.playing) _playing.set(t.playing);
  if (_activeUnits() !== t.activeUnits) _activeUnits.set(t.activeUnits);
  if (_wallClamped() !== t.wallClamped) _wallClamped.set(t.wallClamped);
  if (_voxelCount() !== t.voxelCount) _voxelCount.set(t.voxelCount);
  if (_lipschitzBound() !== t.lipschitzBound) _lipschitzBound.set(t.lipschitzBound);
  _entities.set(t.entities);
  syncActiveLines(t.activeLines);
  syncMcpFields(t);
}

/** Pulls the full native snapshot and updates only changed fine-grained signals inside one `batch()`. */
export function refreshStudioState() {
  const next = readSnapshot();
  const changedDocument =
    next.activeFile !== _activeFile() ||
    next.files[next.activeFile]?.relPath !== _files()[_activeFile()]?.relPath ||
    next.source !== _source();
  _lastRevision = next.revision;
  batch(() => {
    if (changedDocument) {
      clearTimeout(compileTimer);
      clearTimeout(recoveryTimer);
      pendingCompile.set(false);
      refreshSyntax();
    }
    _frameTick.set(_frameTick() + 1);
    _snap.set(next);

    // Update `_source` BEFORE `_activeFile` inside one reactive batch so `<Editor>`
    // receives the new buffer text and its matching decorations in a single pass.
    if (_source() !== next.source) _source.set(next.source);
    if (_hasWorkspace() !== next.hasWorkspace) _hasWorkspace.set(next.hasWorkspace);
    if (_isDemoWorkspace() !== next.isDemoWorkspace) _isDemoWorkspace.set(next.isDemoWorkspace);
    if (_workspaceName() !== next.workspaceName) _workspaceName.set(next.workspaceName);
    if (_workspacePath() !== next.workspacePath) _workspacePath.set(next.workspacePath);
    const prevRecent = _recentWorkspaces();
    const recentChanged =
      prevRecent.length !== next.recentWorkspaces.length ||
      prevRecent.some(
        (r, i) =>
          r.path !== next.recentWorkspaces[i].path ||
          r.exists !== next.recentWorkspaces[i].exists,
      );
    if (recentChanged) _recentWorkspaces.set(next.recentWorkspaces);
    if (_worldName() !== next.worldName) _worldName.set(next.worldName);

    const prevFiles = _files();
    const filesChanged =
      prevFiles.length !== next.files.length ||
      prevFiles.some(
        (f, i) =>
          f.name !== next.files[i].name ||
          f.relPath !== next.files[i].relPath ||
          f.kind !== next.files[i].kind ||
          f.dirty !== next.files[i].dirty ||
          f.lines !== next.files[i].lines,
      );
    if (filesChanged) _files.set(next.files);

    const prevAssets = _assets();
    const assetsChanged =
      prevAssets.length !== next.assets.length ||
      prevAssets.some((a, i) => a !== next.assets[i]);
    if (assetsChanged) _assets.set(next.assets);

    const prevDirs = _dirs();
    const dirsChanged =
      prevDirs.length !== next.dirs.length ||
      prevDirs.some((d, i) => d !== next.dirs[i]);
    if (dirsChanged) _dirs.set(next.dirs);

    if (_activeFile() !== next.activeFile) _activeFile.set(next.activeFile);
    if (_activeDmk() !== next.activeDmk) _activeDmk.set(next.activeDmk);
    if (_activeWorld() !== next.activeWorld) _activeWorld.set(next.activeWorld);
    if (_activeShader() !== next.activeShader) _activeShader.set(next.activeShader);
    if (_worldBinding() !== next.worldBinding) _worldBinding.set(next.worldBinding);
    if (_kirVersion() !== next.kirVersion) _kirVersion.set(next.kirVersion);
    if (_replayEvents() !== next.replayEvents) _replayEvents.set(next.replayEvents);
    if (_accelerationMode() !== next.accelerationMode) {
      _accelerationMode.set(next.accelerationMode);
    }
    if (_renderStyle() !== next.renderStyle) _renderStyle.set(next.renderStyle);
    if (_autoOrbit() !== next.autoOrbit) _autoOrbit.set(next.autoOrbit);
    if (_showGrid() !== next.showGrid) _showGrid.set(next.showGrid);
    if (_showEmitter() !== next.showEmitter) _showEmitter.set(next.showEmitter);
    if (_showTarget() !== next.showTarget) _showTarget.set(next.showTarget);
    if (_showTerrain() !== next.showTerrain) _showTerrain.set(next.showTerrain);
    if (_playbackSpeed() !== next.playbackSpeed) _playbackSpeed.set(next.playbackSpeed);

    const prevDiags = _diagnostics();
    const diagsChanged =
      prevDiags.length !== next.diagnostics.length ||
      prevDiags.some(
        (d, i) =>
          d.line !== next.diagnostics[i].line ||
          d.message !== next.diagnostics[i].message,
      );
    if (diagsChanged) _diagnostics.set(next.diagnostics);

    const prevMarkers = _replayMarkers();
    const markersChanged =
      prevMarkers.length !== next.replayMarkers.length ||
      prevMarkers.some(
        (m, i) =>
          m.t !== next.replayMarkers[i].t || m.kind !== next.replayMarkers[i].kind,
      );
    if (markersChanged) _replayMarkers.set(next.replayMarkers);

    syncTelemetryFields(next);
  });
}

/** Bumps the frame tick signal without triggering a full snapshot parse (used by camera drag/zoom). */
export function bumpFrameTick() {
  _frameTick.set(_frameTick() + 1);
}

/** Starts the lightweight 10 Hz HUD telemetry poller (`GpuView` renders natively at 60/120+ FPS). */
export function startStudioTicker() {
  if (_tickerStarted) return;
  _tickerStarted = true;
  applyInitialPreferences();
  reportStorageError(KisekiStudio.startupError());
  setInterval(() => {
    if (!_hasWorkspace()) return;
    KisekiStudio.tick(0.1);
    const telemetry = readTelemetry();
    if (!telemetry) return;
    if (telemetry.revision !== _lastRevision) {
      refreshStudioState();
      return;
    }
    batch(() => {
      _frameTick.set(_frameTick() + 1);
      syncTelemetryFields(telemetry);
    });
  }, 100);
}

function refreshSyntax() {
  clearTimeout(syntaxTimer);
  syntaxTimer = undefined;
  syntaxVersion.set(syntaxVersion() + 1);
}

function compileDraft() {
  clearTimeout(compileTimer);
  compileTimer = undefined;
  if (!pendingCompile()) return;
  KisekiStudio.compileDraft();
  batch(() => {
    pendingCompile.set(false);
    refreshStudioState();
  });
  if (_diagnostics().length && _files()[_activeFile()]?.kind === "dmk") {
    recoveryTimer = setTimeout(() => {
      KisekiStudio.recoverDiagnostics();
      refreshStudioState();
    }, 320);
  }
}

// Tracked read-only accessors
export const studioSnap = () => _snap();
export const hasWorkspace = () => _hasWorkspace();
export const isDemoWorkspace = () => _isDemoWorkspace();
export const workspaceName = () => _workspaceName();
export const workspacePath = () => _workspacePath();
export const recentWorkspaces = () => _recentWorkspaces();
export const activeWorldName = () => _worldName();
export const workspaceFiles = () => _files();
export const workspaceAssets = () => _assets();
export const workspaceDirs = () => _dirs();
export const activeFileIndex = () => _activeFile();
export const activeDmkIndex = () => _activeDmk();
export const activeWorldIndex = () => _activeWorld();
export const activeShaderIndex = () => _activeShader();
export const worldBindingSource = () => _worldBinding();
export const activeDmkSource = () => _source();
export const activeDiagnostics = () => _diagnostics();
export const replayMarkers = () => _replayMarkers();
export const kirVersion = () => _kirVersion();
export const replayEventCount = () => _replayEvents();
export const accelerationMode = () => _accelerationMode();
export const rendererStatus = () => _rendererStatus();
export const renderStyle = () => _renderStyle();
export const autoOrbitEnabled = () => _autoOrbit();
export const showGridEnabled = () => _showGrid();
export const showEmitterEnabled = () => _showEmitter();
export const showTargetEnabled = () => _showTarget();
export const showTerrainEnabled = () => _showTerrain();
export const playbackSpeed = () => _playbackSpeed();
export const editorSyntaxVersion = () => syntaxVersion();
export const isCompilePending = () => pendingCompile();
export const activeFileSaved = () => savedPath() === _files()[_activeFile()]?.relPath;

export const simTime = () => _simTime();
export const spellDuration = () => _duration();
export const isPlaying = () => _playing();
export const activeUnitCount = () => _activeUnits();
export const wallClampedCount = () => _wallClamped();
export const voxelCount = () => _voxelCount();
export const lipschitzBound = () => _lipschitzBound();
export const worldEntities = () => _entities();
export const activeExecLines = () => _activeLines();
export const studioFrameTick = () => _frameTick();

export const mcpEnabled = () => _mcpEnabled();
export const mcpRunning = () => _mcpRunning();
export const mcpPort = () => _mcpPort();
export const mcpAddr = () => _mcpAddr();
export const mcpError = () => _mcpError();

export function openWorkspaceAt(path: string): boolean {
  const err = KisekiStudio.openWorkspace(path);
  if (err) {
    reportStorageError(err);
    return false;
  }
  refreshStudioState();
  return true;
}

export function pickAndOpenWorkspace(): boolean {
  const dir = KisekiStudio.pickWorkspaceFolder();
  if (!dir) return false;
  return openWorkspaceAt(dir);
}

export function pickAndCreateWorkspace(): boolean {
  const dir = KisekiStudio.pickWorkspaceFolder();
  if (!dir) return false;
  const err = KisekiStudio.createWorkspace(dir);
  if (err) {
    reportStorageError(err);
    return false;
  }
  refreshStudioState();
  return true;
}

export function openDemoWorkspace() {
  const err = KisekiStudio.openDemoWorkspace();
  if (err) {
    reportStorageError(err);
    return;
  }
  refreshStudioState();
}

export function closeWorkspace() {
  KisekiStudio.closeWorkspace();
  refreshStudioState();
}

export function removeRecentWorkspace(path: string) {
  KisekiStudio.removeRecentWorkspace(path);
  refreshStudioState();
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

export async function importWorkspaceFile() {
  try {
    const [picked] = await Picker.pickFiles({
      filters: [{ name: "Kiseki", extensions: ["dmk", "world", "wgsl", "png"] }],
      maxSize: 5 * 1024 * 1024,
    });
    if (!picked) return;
    if (!picked.file) throw new Error("File exceeds 5 MiB");
    const isPng = picked.name.toLowerCase().endsWith(".png");
    const err = isPng
      ? KisekiStudio.importTexture(picked.name, bytesToBase64(new Uint8Array(await picked.file.arrayBuffer())))
      : KisekiStudio.importFile(picked.name, await picked.file.text());
    if (err) return reportStorageError(err);
    refreshStudioState();
    showToast({ key: "import", kind: "success", message: t("toast.imported", { name: picked.name }) });
  } catch (error) {
    reportStorageError(String(error));
  }
}

export function downloadActiveFile() {
  reportStorageError(KisekiStudio.downloadFile());
}

// Workspace & .dmk editing actions
export function selectDmkFile(index: number) {
  KisekiStudio.selectFile(index);
  refreshStudioState();
}

export function createNewDmkFile() {
  KisekiStudio.createNewFile();
  refreshStudioState();
  if (platform.os === "web") saveWorkspaceFile(_activeFile());
}

export function createNewWorldFile() {
  KisekiStudio.createNewWorldFile();
  refreshStudioState();
  if (platform.os === "web") saveWorkspaceFile(_activeFile());
}

export function createNewShaderFile() {
  KisekiStudio.createNewShaderFile();
  refreshStudioState();
  if (platform.os === "web") saveWorkspaceFile(_activeFile());
}

export function openActiveWorldFile() {
  const idx = _activeWorld();
  if (idx >= 0) {
    KisekiStudio.selectFile(idx);
    setEditorOpen(true);
    navigateTo("studio");
    refreshStudioState();
  } else {
    createNewWorldFile();
    setEditorOpen(true);
    navigateTo("studio");
  }
}

/** Creates a new `.dmk` or `.world` file from a Docs recipe and opens it in Studio. */
export function openDocRecipeInStudio(lang: "dmk" | "world", source: string) {
  if (!_hasWorkspace()) {
    openDemoWorkspace();
  }
  if (lang === "dmk") {
    createNewDmkFile();
  } else {
    createNewWorldFile();
  }
  updateDmkSource(source);
  setEditorOpen(true);
  setPlayerOpen(true);
  navigateTo("studio");
}

export function setWorldOverride(worldIndex: number) {
  KisekiStudio.setWorldOverride(worldIndex);
  refreshStudioState();
}

export function clearWorldOverride() {
  KisekiStudio.setWorldOverride(-2);
  refreshStudioState();
}

export function setShaderOverride(shaderIndex: number) {
  KisekiStudio.setShaderOverride(shaderIndex);
  refreshStudioState();
}

function saveFile(index: number, reason: "manual" | "auto") {
  const file = _files()[index];
  if (!file) return;
  const { relPath, name } = file;
  cancelAutoSave(relPath);
  const key = "save:" + relPath;
  dismissToast("saved:" + relPath);
  const err = KisekiStudio.saveFile(index);
  if (err) {
    const conflict = err.includes("another tab");
    showToast({
      key,
      kind: conflict ? "warning" : "error",
      message: t("toast.saveFailed", { name, error: err }),
      action: conflict
        ? { label: t("fileTree.refresh"), run: refreshWorkspaceFiles }
        : {
            label: t("toast.retry"),
            run: () => {
              const current = _files().findIndex((entry) => entry.relPath === relPath);
              if (current >= 0) saveWorkspaceFile(current);
            },
          },
    });
    return;
  }
  dismissToast(key);
  refreshStudioState();
  if (reason === "manual") {
    showToast({ key: "saved:" + relPath, kind: "success", message: t("toast.saved", { name }) });
  } else if (_activeFile() === index) {
    clearTimeout(savedTimer);
    savedPath.set(relPath);
    savedTimer = setTimeout(() => savedPath.set(""), 2000);
  }
}

export function saveWorkspaceFile(index: number) {
  if (index === _activeFile()) compileDraft();
  saveFile(index, "manual");
}

export function renameWorkspaceFile(index: number, newName: string): string {
  const previous = _files()[index].relPath;
  if (index === _activeFile()) compileDraft();
  const err = KisekiStudio.renameFile(index, newName);
  if (err) reportStorageError(err);
  refreshStudioState();
  if (!err) {
    dismissToast("save:" + previous);
    dismissToast("saved:" + previous);
  }
  if (!err && pendingSaves.has(previous)) {
    cancelAutoSave(previous);
    scheduleAutoSave(_files()[index].relPath);
  }
  return err;
}

export function duplicateWorkspaceFile(index: number) {
  const err = KisekiStudio.duplicateFile(index);
  if (err) reportStorageError(err);
  refreshStudioState();
}

export function deleteWorkspaceFile(index: number) {
  compileDraft();
  const target = _files()[index];
  const err = KisekiStudio.deleteFile(index);
  if (!err && target) {
    const path = target.relPath;
    cancelAutoSave(path);
    dismissToast("save:" + path);
    dismissToast("saved:" + path);
    showToast({
      key: `deleted:${path}`,
      kind: "success",
      message: t("fileTree.toast.deleted", { name: target.name }),
    });
  }
  if (err) reportStorageError(err);
  refreshStudioState();
}

export function createWorkspaceFileInDir(dirRel: string, name: string): string {
  compileDraft();
  const err = KisekiStudio.createFileInDir(dirRel, name);
  if (err) reportStorageError(err);
  refreshStudioState();
  return err;
}

export function moveWorkspaceFile(index: number, targetDir: string): string {
  if (index === _activeFile()) compileDraft();
  const err = KisekiStudio.moveFile(index, targetDir);
  if (err) reportStorageError(err);
  refreshStudioState();
  return err;
}

export function createWorkspaceDir(relPath: string): string {
  const err = KisekiStudio.createDir(relPath);
  if (err) reportStorageError(err);
  refreshStudioState();
  return err;
}

export function renameWorkspaceDir(oldRel: string, newRel: string): string {
  compileDraft();
  const err = KisekiStudio.renameDir(oldRel, newRel);
  if (err) reportStorageError(err);
  refreshStudioState();
  return err;
}

export function moveWorkspaceDir(srcDir: string, targetParentDir: string): string {
  compileDraft();
  const err = KisekiStudio.moveDir(srcDir, targetParentDir);
  if (err) reportStorageError(err);
  refreshStudioState();
  return err;
}

export function deleteWorkspaceDir(relPath: string): string {
  compileDraft();
  const err = KisekiStudio.deleteDir(relPath);
  if (err) {
    reportStorageError(err);
  } else {
    const name = relPath.split("/").pop() ?? relPath;
    showToast({
      key: `deleted:${relPath}`,
      kind: "success",
      message: t("fileTree.toast.deleted", { name }),
    });
  }
  refreshStudioState();
  return err;
}

export function renameWorkspaceAsset(oldRel: string, newName: string): string {
  const err = KisekiStudio.renameAsset(oldRel, newName);
  if (err) reportStorageError(err);
  refreshStudioState();
  return err;
}

export function moveWorkspaceAsset(oldRel: string, targetDir: string): string {
  const err = KisekiStudio.moveAsset(oldRel, targetDir);
  if (err) reportStorageError(err);
  refreshStudioState();
  return err;
}

export function deleteWorkspaceAsset(relPath: string): string {
  const err = KisekiStudio.deleteAsset(relPath);
  if (err) {
    reportStorageError(err);
  } else {
    const name = relPath.split("/").pop() ?? relPath;
    showToast({
      key: `deleted:${relPath}`,
      kind: "success",
      message: t("fileTree.toast.deleted", { name }),
    });
  }
  refreshStudioState();
  return err;
}

export function undoWorkspaceDelete(): boolean {
  const res = KisekiStudio.undoDelete();
  if (!res) return false;
  if (res.startsWith("err:")) {
    reportStorageError(res.slice(4));
    return false;
  }
  const label = res.startsWith("ok:") ? res.slice(3) : res;
  refreshStudioState();
  showToast({
    key: `restored:${label}`,
    kind: "success",
    message: t("fileTree.toast.restored", { name: label }),
  });
  return true;
}

export function revealInExplorer(relPath = "") {
  const err = KisekiStudio.revealInExplorer(relPath);
  if (err) reportStorageError(err);
}

export function refreshWorkspaceFiles() {
  compileDraft();
  reportStorageError(KisekiStudio.refreshWorkspace());
  refreshStudioState();
}

export function resetBrowserWorkspace() {
  for (const path of Array.from(pendingSaves.keys())) {
    cancelAutoSave(path);
  }
  const err = KisekiStudio.resetBrowserWorkspace();
  if (err) reportStorageError(err);
  refreshStudioState();
}

function cancelAutoSave(path: string) {
  const timer = pendingSaves.get(path);
  if (timer !== undefined) clearTimeout(timer);
  pendingSaves.delete(path);
}

function scheduleAutoSave(path: string) {
  cancelAutoSave(path);
  const timer = setTimeout(() => {
    pendingSaves.delete(path);
    const index = _files().findIndex((file) => file.relPath === path && file.dirty);
    if (index < 0 || !editorAutoSave()) return;
    saveFile(index, "auto");
  }, 800);
  pendingSaves.set(path, timer);
}

export function updateDmkSource(source: string) {
  if (source === _source()) return;
  const index = _activeFile();
  const file = _files()[index];
  KisekiStudio.editSource(source);
  batch(() => {
    _source.set(source);
    if (!file.dirty) {
      const files = _files().slice();
      files[index] = { ...file, dirty: true };
      _files.set(files);
    }
    if (_diagnostics().length) _diagnostics.set([]);
    pendingCompile.set(true);
    savedPath.set("");
  });
  dismissToast("saved:" + file.relPath);
  clearTimeout(recoveryTimer);
  clearTimeout(compileTimer);
  compileTimer = setTimeout(compileDraft, 220);
  if (syntaxTimer === undefined) syntaxTimer = setTimeout(refreshSyntax, 60);
  if (editorAutoSave()) scheduleAutoSave(file.relPath);
}

export function saveActiveDmkFile() {
  saveWorkspaceFile(_activeFile());
}
