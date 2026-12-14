import { batch, colorScheme, locale, setColorScheme, signal } from "nsh";
import { setLocale } from "nsh/i18n";
import { KisekiStudio } from "kiseki-studio-native";

export interface FileSummary {
  name: string;
  relPath: string;
  kind: "dmk" | "world" | "wgsl";
  dirty: boolean;
  lines: number;
}

export interface EntityPose {
  name: string;
  pose: [number, number, number];
}

export interface CompileDiag {
  line: number;
  column: number;
  message: string;
}

export interface ActiveLine {
  line: number;
  phase: string;
  emitter: string;
  activeUnits: number;
  dotColor: string;
}

export interface ReplayMarker {
  t: number;
  kind: string;
}

export type WorldBindingKind = "directive" | "sibling" | "override" | "empty";
export type RenderStyle = "3d" | "2d";

export interface StudioSnapshot {
  workspaceName: string;
  projectRoot: string;
  mcpEnabled: boolean;
  mcpRunning: boolean;
  mcpPort: number;
  mcpAddr: string;
  mcpError: string;
  files: FileSummary[];
  activeFile: number;
  activeDmk: number;
  activeWorld: number;
  activeShader: number;
  worldBinding: WorldBindingKind;
  source: string;
  simTime: number;
  duration: number;
  playing: boolean;
  playbackSpeed: number;
  autoOrbit: boolean;
  showGrid: boolean;
  renderStyle: RenderStyle;
  orbitDistance: number;
  showTarget: boolean;
  targetPose: [number, number, number];
  entities: EntityPose[];
  showTerrain: boolean;
  voxelCount: number;
  activeUnits: number;
  wallClamped: number;
  lipschitzBound: number;
  replayEvents: number;
  kirVersion: string;
  worldName: string;
  diagnostics: CompileDiag[];
  activeLines: ActiveLine[];
  replayMarkers: ReplayMarker[];
}

export type StudioRoute = "studio" | "settings";
export type ThemePreference = "dark" | "light" | "system";

interface PersistedStudioConfig {
  general?: { theme?: string; locale?: string };
  editor?: {
    auto_save?: boolean;
    font_size?: number;
    soft_wrap?: boolean;
    line_numbers?: boolean;
    indent_guides?: boolean;
    live_exec_highlight?: boolean;
    param_hints?: boolean;
  };
  widgets?: {
    file_tree?: boolean;
    editor?: boolean;
    player?: boolean;
    exec_overlay?: boolean;
    sandbox_overlay?: boolean;
    timeline?: boolean;
  };
}

function loadPersistedConfig(): PersistedStudioConfig {
  try {
    if (typeof KisekiStudio.loadConfigJson === "function") {
      return JSON.parse(KisekiStudio.loadConfigJson()) as PersistedStudioConfig;
    }
  } catch {
    // Fall back to defaults.
  }
  return {};
}

function parseThemePreference(raw: string | undefined): ThemePreference {
  if (raw === "light" || raw === "system" || raw === "dark") return raw;
  return "dark";
}

const DEFAULT_SNAPSHOT: StudioSnapshot = {
  workspaceName: "assets",
  projectRoot: ".",
  mcpEnabled: false,
  mcpRunning: false,
  mcpPort: 47321,
  mcpAddr: "127.0.0.1:47321",
  mcpError: "",
  files: [],
  activeFile: 0,
  activeDmk: 0,
  activeWorld: -1,
  activeShader: -1,
  worldBinding: "empty",
  source: "",
  simTime: 0,
  duration: 12,
  playing: false,
  playbackSpeed: 1.0,
  autoOrbit: true,
  showGrid: true,
  renderStyle: "3d",
  orbitDistance: 15.5,
  showTarget: true,
  targetPose: [3.6, 0.9, 1.4],
  entities: [],
  showTerrain: true,
  voxelCount: 0,
  activeUnits: 0,
  wallClamped: 0,
  lipschitzBound: 1.0,
  replayEvents: 0,
  kirVersion: "0.2.0",
  worldName: "arena_demo",
  diagnostics: [],
  activeLines: [],
  replayMarkers: [],
};

function readSnapshot(): StudioSnapshot {
  try {
    const parsed = JSON.parse(
      KisekiStudio.snapshotJson(),
    ) as Partial<StudioSnapshot>;
    return {
      ...DEFAULT_SNAPSHOT,
      ...parsed,
    };
  } catch {
    return DEFAULT_SNAPSHOT;
  }
}

// Private reactive signals owned solely by studioStore
const _initial = readSnapshot();
const _cfg = loadPersistedConfig();
const _initialTheme = parseThemePreference(_cfg.general?.theme);

const _snap = signal<StudioSnapshot>(_initial);
const _workspaceName = signal<string>(_initial.workspaceName);
const _worldName = signal<string>(_initial.worldName);
const _files = signal<FileSummary[]>(_initial.files);
const _activeFile = signal<number>(_initial.activeFile);
const _activeDmk = signal<number>(_initial.activeDmk);
const _activeWorld = signal<number>(_initial.activeWorld);
const _activeShader = signal<number>(_initial.activeShader);
const _worldBinding = signal<WorldBindingKind>(_initial.worldBinding);
const _source = signal<string>(_initial.source);
const _diagnostics = signal<CompileDiag[]>(_initial.diagnostics);
const _activeLines = signal<ActiveLine[]>(_initial.activeLines);
const _replayMarkers = signal<ReplayMarker[]>(_initial.replayMarkers);
const _mcpEnabled = signal<boolean>(_initial.mcpEnabled);
const _mcpRunning = signal<boolean>(_initial.mcpRunning);
const _mcpPort = signal<number>(_initial.mcpPort);
const _mcpAddr = signal<string>(_initial.mcpAddr);
const _mcpError = signal<string>(_initial.mcpError);
const _frameTick = signal(0);
const _route = signal<StudioRoute>("studio");
const _themePref = signal<ThemePreference>(_initialTheme);
const _fileTreeOpen = signal(_cfg.widgets?.file_tree ?? true);
const _fileTreeWidth = signal(216);
const _editorOpen = signal(_cfg.widgets?.editor ?? true);
const _playerOpen = signal(_cfg.widgets?.player ?? true);
const _editorWidth = signal(380);
const _showExecWidget = signal(_cfg.widgets?.exec_overlay ?? false);
const _showSandboxWidget = signal(_cfg.widgets?.sandbox_overlay ?? false);
const _showTimeline = signal(_cfg.widgets?.timeline ?? true);
const _saveNotice = signal("");
const _editorAutoSave = signal(_cfg.editor?.auto_save ?? true);
const _editorFontSize = signal(_cfg.editor?.font_size ?? 12);
const _editorSoftWrap = signal(_cfg.editor?.soft_wrap ?? false);
const _editorLineNumbers = signal(_cfg.editor?.line_numbers ?? true);
const _editorIndentGuides = signal(_cfg.editor?.indent_guides ?? false);
const _editorLiveExecHighlight = signal(_cfg.editor?.live_exec_highlight ?? true);
const _editorParamHints = signal(_cfg.editor?.param_hints ?? true);
let _autoSaveTimer: ReturnType<typeof setTimeout> | null = null;
let _tickerStarted = false;

function persistUiConfig() {
  if (typeof KisekiStudio.saveUiConfigJson !== "function") return;
  const payload = {
    general: {
      theme: _themePref(),
      locale: locale(),
    },
    editor: {
      auto_save: _editorAutoSave(),
      font_size: _editorFontSize(),
      soft_wrap: _editorSoftWrap(),
      line_numbers: _editorLineNumbers(),
      indent_guides: _editorIndentGuides(),
      live_exec_highlight: _editorLiveExecHighlight(),
      param_hints: _editorParamHints(),
    },
    widgets: {
      file_tree: _fileTreeOpen(),
      editor: _editorOpen(),
      player: _playerOpen(),
      exec_overlay: _showExecWidget(),
      sandbox_overlay: _showSandboxWidget(),
      timeline: _showTimeline(),
    },
  };
  KisekiStudio.saveUiConfigJson(JSON.stringify(payload));
}

function syncWorkspaceSignals(next: StudioSnapshot) {
  batch(() => {
    // Update `_source` BEFORE `_activeFile` inside one reactive batch so `<Editor>`
    // receives the new buffer text and its matching decorations in a single pass.
    if (_source() !== next.source) _source.set(next.source);
    if (_workspaceName() !== next.workspaceName) {
      _workspaceName.set(next.workspaceName);
    }
    if (_worldName() !== next.worldName) {
      _worldName.set(next.worldName);
    }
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
    if (_activeFile() !== next.activeFile) _activeFile.set(next.activeFile);
    if (_activeDmk() !== next.activeDmk) _activeDmk.set(next.activeDmk);
    if (_activeWorld() !== next.activeWorld) _activeWorld.set(next.activeWorld);
    if (_activeShader() !== next.activeShader)
      _activeShader.set(next.activeShader);
    if (_worldBinding() !== next.worldBinding)
      _worldBinding.set(next.worldBinding);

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
    syncActiveLinesSignal(next.activeLines);
    syncMcpSignals(next);
  });
}

function syncMcpSignals(next: StudioSnapshot) {
  if (_mcpEnabled() !== next.mcpEnabled) _mcpEnabled.set(next.mcpEnabled);
  if (_mcpRunning() !== next.mcpRunning) _mcpRunning.set(next.mcpRunning);
  if (_mcpPort() !== next.mcpPort) _mcpPort.set(next.mcpPort);
  if (_mcpAddr() !== next.mcpAddr) _mcpAddr.set(next.mcpAddr);
  if (_mcpError() !== next.mcpError) _mcpError.set(next.mcpError);
}

function syncActiveLinesSignal(nextLines: ActiveLine[]) {
  const prev = _activeLines();
  const changed =
    prev.length !== nextLines.length ||
    prev.some(
      (a, i) =>
        a.line !== nextLines[i].line || a.dotColor !== nextLines[i].dotColor,
    );
  if (changed) _activeLines.set(nextLines);
}

/** Starts the lightweight 10 Hz HUD telemetry poller (`GpuView` renders natively at 60/120+ FPS). */
export function startStudioTicker() {
  if (_tickerStarted) return;
  _tickerStarted = true;
  setColorScheme(_initialTheme);
  if (_cfg.general?.locale) {
    setLocale(_cfg.general.locale);
  }
  setInterval(() => {
    KisekiStudio.tick(0.1);
    const next = readSnapshot();
    batch(() => {
      _frameTick.set(_frameTick() + 1);
      _snap.set(next);
      syncActiveLinesSignal(next.activeLines);
      syncMcpSignals(next);
    });
  }, 100);
}

function refresh() {
  const next = readSnapshot();
  _frameTick.set(_frameTick() + 1);
  _snap.set(next);
  syncWorkspaceSignals(next);
}

// Tracked read-only accessors
export const studioSnap = () => _snap();
export const workspaceName = () => _workspaceName();
export const workspaceFiles = () => _files();
export const activeFileIndex = () => _activeFile();
export const activeDmkIndex = () => _activeDmk();
export const activeWorldIndex = () => _activeWorld();
export const activeShaderIndex = () => _activeShader();
export const worldBindingSource = () => _worldBinding();
export const activeDmkSource = () => _source();
export const activeDiagnostics = () => _diagnostics();
export const activeExecLines = () => _activeLines();
export const replayMarkers = () => _replayMarkers();
export const mcpEnabled = () => _mcpEnabled();
export const mcpRunning = () => _mcpRunning();
export const mcpPort = () => _mcpPort();
export const mcpAddr = () => _mcpAddr();
export const mcpError = () => _mcpError();
export const activeWorldName = () => _worldName();
export const studioFrameTick = () => _frameTick();
export const activeRoute = () => _route();
export const themePreference = () => _themePref();
export const isDarkTheme = () => colorScheme() === "dark";
export const isFileTreeOpen = () => _fileTreeOpen();
export const fileTreeWidth = () => _fileTreeWidth();
export const isEditorOpen = () => _editorOpen();
export const isPlayerOpen = () => _playerOpen();
export const editorPanelWidth = () => _editorWidth();
export const isExecWidgetVisible = () => _showExecWidget();
export const isSandboxWidgetVisible = () => _showSandboxWidget();
export const isTimelineVisible = () => _showTimeline();
export const saveNoticeText = () => _saveNotice();
export const editorAutoSave = () => _editorAutoSave();
export const editorFontSize = () => _editorFontSize();
export const editorSoftWrap = () => _editorSoftWrap();
export const editorLineNumbers = () => _editorLineNumbers();
export const editorIndentGuides = () => _editorIndentGuides();
export const editorLiveExecHighlight = () => _editorLiveExecHighlight();
export const editorParamHints = () => _editorParamHints();

export function setEditorAutoSave(enabled: boolean) {
  _editorAutoSave.set(enabled);
  persistUiConfig();
}

export function setEditorFontSize(size: number) {
  _editorFontSize.set(Math.min(20, Math.max(10, size)));
  persistUiConfig();
}

export function setEditorSoftWrap(enabled: boolean) {
  _editorSoftWrap.set(enabled);
  persistUiConfig();
}

export function setEditorLineNumbers(enabled: boolean) {
  _editorLineNumbers.set(enabled);
  persistUiConfig();
}

export function setEditorIndentGuides(enabled: boolean) {
  _editorIndentGuides.set(enabled);
  persistUiConfig();
}

export function setEditorLiveExecHighlight(enabled: boolean) {
  _editorLiveExecHighlight.set(enabled);
  persistUiConfig();
}

export function setEditorParamHints(enabled: boolean) {
  _editorParamHints.set(enabled);
  persistUiConfig();
}

// Navigation & widget layout actions
export function navigateTo(route: StudioRoute) {
  _route.set(route);
}

export function setThemePreference(pref: ThemePreference) {
  _themePref.set(pref);
  setColorScheme(pref);
  persistUiConfig();
}

export function setLocalePreference(nextLocale: string) {
  setLocale(nextLocale);
  persistUiConfig();
}

export function toggleLightDarkTheme() {
  const next: ThemePreference = colorScheme() === "dark" ? "light" : "dark";
  setThemePreference(next);
}

export function toggleFileTreePanel() {
  setFileTreeOpen(!_fileTreeOpen());
}

export function setFileTreeOpen(open: boolean) {
  if (open && _fileTreeWidth() > 260) {
    _fileTreeWidth.set(216);
  }
  _fileTreeOpen.set(open);
  if (!open && !_editorOpen() && !_playerOpen()) {
    _editorOpen.set(true);
  }
  persistUiConfig();
}

export function setFileTreeWidth(width: number) {
  _fileTreeWidth.set(Math.max(150, width));
}

export function toggleEditorPanel() {
  setEditorOpen(!_editorOpen());
}

export function setEditorOpen(open: boolean) {
  batch(() => {
    if (open) {
      if (_fileTreeWidth() > 260) _fileTreeWidth.set(216);
      if (_editorWidth() > 560) _editorWidth.set(400);
    }
    _editorOpen.set(open);
    if (!open && !_fileTreeOpen() && !_playerOpen()) {
      _playerOpen.set(true);
    }
  });
  persistUiConfig();
}

export function togglePlayerPanel() {
  setPlayerOpen(!_playerOpen());
}

export function setPlayerOpen(open: boolean) {
  batch(() => {
    if (open) {
      if (_fileTreeWidth() > 260) _fileTreeWidth.set(216);
      if (_editorWidth() > 520) _editorWidth.set(400);
    }
    _playerOpen.set(open);
    if (!open && !_fileTreeOpen() && !_editorOpen()) {
      _editorOpen.set(true);
    }
  });
  persistUiConfig();
}

export function setEditorPanelWidth(width: number) {
  _editorWidth.set(Math.max(220, width));
}

export function toggleExecWidget() {
  _showExecWidget.set(!_showExecWidget());
  persistUiConfig();
}

export function toggleSandboxWidget() {
  _showSandboxWidget.set(!_showSandboxWidget());
  persistUiConfig();
}

export function toggleTimelineDock() {
  _showTimeline.set(!_showTimeline());
  persistUiConfig();
}

// Workspace & .dmk editing actions
export function selectDmkFile(index: number) {
  KisekiStudio.selectFile(index);
  refresh();
}

export function createNewDmkFile() {
  KisekiStudio.createNewFile();
  refresh();
}

export function createNewWorldFile() {
  if (typeof KisekiStudio.createNewWorldFile === "function") {
    KisekiStudio.createNewWorldFile();
  }
  refresh();
}

export function createNewShaderFile() {
  if (typeof KisekiStudio.createNewShaderFile === "function") {
    KisekiStudio.createNewShaderFile();
  }
  refresh();
}

export function openActiveWorldFile() {
  const idx = _activeWorld();
  if (idx >= 0) {
    KisekiStudio.selectFile(idx);
    setEditorOpen(true);
    navigateTo("studio");
    refresh();
  } else {
    createNewWorldFile();
    setEditorOpen(true);
    navigateTo("studio");
  }
}

export function setWorldOverride(worldIndex: number) {
  if (typeof KisekiStudio.setWorldOverride === "function") {
    KisekiStudio.setWorldOverride(worldIndex);
  }
  refresh();
}

export function clearWorldOverride() {
  if (typeof KisekiStudio.setWorldOverride === "function") {
    KisekiStudio.setWorldOverride(-2);
  }
  refresh();
}

export function setShaderOverride(shaderIndex: number) {
  if (typeof KisekiStudio.setShaderOverride === "function") {
    KisekiStudio.setShaderOverride(shaderIndex);
  }
  refresh();
}

export function saveWorkspaceFile(index: number) {
  const err =
    typeof KisekiStudio.saveFile === "function"
      ? KisekiStudio.saveFile(index)
      : KisekiStudio.saveActiveFile();
  _saveNotice.set(err ? `Err: ${err}` : "Saved");
  refresh();
  setTimeout(() => _saveNotice.set(""), 1800);
}

export function renameWorkspaceFile(index: number, newName: string): string {
  if (typeof KisekiStudio.renameFile !== "function") return "";
  const err = KisekiStudio.renameFile(index, newName);
  if (err) {
    _saveNotice.set(`Err: ${err}`);
    setTimeout(() => _saveNotice.set(""), 2200);
  }
  refresh();
  return err;
}

export function duplicateWorkspaceFile(index: number) {
  if (typeof KisekiStudio.duplicateFile !== "function") return;
  const err = KisekiStudio.duplicateFile(index);
  if (err) {
    _saveNotice.set(`Err: ${err}`);
    setTimeout(() => _saveNotice.set(""), 2200);
  }
  refresh();
}

export function deleteWorkspaceFile(index: number) {
  if (typeof KisekiStudio.deleteFile !== "function") return;
  const err = KisekiStudio.deleteFile(index);
  if (err) {
    _saveNotice.set(`Err: ${err}`);
    setTimeout(() => _saveNotice.set(""), 2200);
  }
  refresh();
}

export function refreshWorkspaceFiles() {
  if (typeof KisekiStudio.refreshWorkspace === "function") {
    KisekiStudio.refreshWorkspace();
  }
  refresh();
}

export function updateDmkSource(source: string) {
  KisekiStudio.updateSource(source);
  refresh();
  if (_editorAutoSave()) {
    if (_autoSaveTimer !== null) clearTimeout(_autoSaveTimer);
    _autoSaveTimer = setTimeout(() => {
      _autoSaveTimer = null;
      const err = KisekiStudio.saveActiveFile();
      if (!err) refresh();
    }, 800);
  }
}

export function saveActiveDmkFile() {
  const err = KisekiStudio.saveActiveFile();
  _saveNotice.set(err ? `Err: ${err}` : "Saved");
  refresh();
  setTimeout(() => _saveNotice.set(""), 1800);
}

// Deterministic timeline & sandbox actions
export function togglePlaying() {
  KisekiStudio.setPlaying(!_snap().playing);
  refresh();
}

export function scrubToTime(t: number) {
  KisekiStudio.setPlaying(false);
  KisekiStudio.setSimTime(t);
  refresh();
}

export function jumpToTime(t: number) {
  KisekiStudio.setSimTime(t);
  refresh();
}

export function stepSimTime(delta: number) {
  KisekiStudio.stepTime(delta);
  refresh();
}

export function toggleHomingTarget() {
  KisekiStudio.setShowTarget(!_snap().showTarget);
  refresh();
}

export function toggleVoxelTerrain() {
  KisekiStudio.setShowTerrain(!_snap().showTerrain);
  refresh();
}

export function toggleWorldGrid() {
  setShowGrid(!_snap().showGrid);
}

export function orbitCamera(dyaw: number, dpitch: number) {
  KisekiStudio.orbitBy(dyaw, dpitch);
  _frameTick.set(_frameTick() + 1);
}

export function panCamera(dxPx: number, dyPx: number) {
  if (typeof KisekiStudio.panBy === "function") {
    KisekiStudio.panBy(dxPx, dyPx);
  }
  _frameTick.set(_frameTick() + 1);
}

export function zoomCamera(factor: number) {
  if (typeof KisekiStudio.zoomBy === "function") {
    KisekiStudio.zoomBy(factor);
  }
  _frameTick.set(_frameTick() + 1);
}

export function focusCameraOnEmitter() {
  if (typeof KisekiStudio.focusEmitter === "function") {
    KisekiStudio.focusEmitter();
  }
  refresh();
}

export interface SemanticTokenSpan {
  line: number;
  startCol: number;
  endCol: number;
  token: "comment" | "keyword" | "string" | "number" | "title" | "attr" | "built";
}

export interface ParamHintSpan {
  line: number;
  startCol: number;
  endCol: number;
  label: string;
}

export interface LspCompletionItem {
  label: string;
  kind: "snippet" | "keyword" | "function" | "reference" | "variable" | "field" | "property" | "text";
  detail?: string | null;
  documentation?: string | null;
  insertText?: string | null;
}

export function getLspSemanticTokens(): SemanticTokenSpan[] {
  if (typeof KisekiStudio.semanticTokensJson !== "function") return [];
  try {
    return JSON.parse(KisekiStudio.semanticTokensJson()) as SemanticTokenSpan[];
  } catch {
    return [];
  }
}

export function getLspParamHints(): ParamHintSpan[] {
  if (typeof KisekiStudio.paramHintsJson !== "function") return [];
  try {
    return JSON.parse(KisekiStudio.paramHintsJson()) as ParamHintSpan[];
  } catch {
    return [];
  }
}

export interface RichHoverDoc {
  badge: string;
  signature: string;
  summary: string;
  params: { name: string; desc: string }[];
  example?: string | null;
}

export function getLspHoverDoc(
  line: number,
  column: number,
): RichHoverDoc | null {
  if (typeof KisekiStudio.hoverJson !== "function") return null;
  try {
    const raw = KisekiStudio.hoverJson(line, column);
    if (!raw) return null;
    return JSON.parse(raw) as RichHoverDoc;
  } catch {
    return null;
  }
}

export function getLspCompletions(
  line: number,
  column: number,
): LspCompletionItem[] {
  if (typeof KisekiStudio.completionsJson !== "function") return [];
  try {
    return JSON.parse(
      KisekiStudio.completionsJson(line, column),
    ) as LspCompletionItem[];
  } catch {
    return [];
  }
}

export function setCameraPreset(preset: "persp" | "top" | "side") {
  if (typeof KisekiStudio.setCameraPreset === "function") {
    KisekiStudio.setCameraPreset(preset);
  }
  refresh();
}

export function setPlaybackSpeed(speed: number) {
  if (typeof KisekiStudio.setPlaybackSpeed === "function") {
    KisekiStudio.setPlaybackSpeed(speed);
  }
  refresh();
}

export function setAutoOrbit(enabled: boolean) {
  if (typeof KisekiStudio.setAutoOrbit === "function") {
    KisekiStudio.setAutoOrbit(enabled);
  }
  refresh();
}

export function setShowGrid(enabled: boolean) {
  if (typeof KisekiStudio.setShowGrid === "function") {
    KisekiStudio.setShowGrid(enabled);
  }
  refresh();
}

export function setRenderStyle(style: RenderStyle) {
  if (typeof KisekiStudio.setRenderStyle === "function") {
    KisekiStudio.setRenderStyle(style);
  }
  refresh();
}

export function setMcpBridge(enabled: boolean, port: number): string {
  const err =
    typeof KisekiStudio.setMcpBridge === "function"
      ? KisekiStudio.setMcpBridge(enabled, port)
      : "";
  refresh();
  return err;
}

export function toggleRenderStyle() {
  setRenderStyle(_snap().renderStyle === "3d" ? "2d" : "3d");
}

export function setOrbitDistance(distance: number) {
  if (typeof KisekiStudio.setOrbitDistance === "function") {
    KisekiStudio.setOrbitDistance(distance);
  }
  refresh();
}

export function resetStudioCamera() {
  if (typeof KisekiStudio.resetCamera === "function") {
    KisekiStudio.resetCamera();
  }
  refresh();
}
