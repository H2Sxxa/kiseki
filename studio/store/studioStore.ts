import { colorScheme, setColorScheme, signal } from "nsh";
import { KisekiStudio } from "kiseki-studio-native";

export interface FileSummary {
  name: string;
  kind: "dmk" | "world";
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

export interface StudioSnapshot {
  files: FileSummary[];
  activeFile: number;
  activeDmk: number;
  activeWorld: number;
  worldBinding: WorldBindingKind;
  source: string;
  simTime: number;
  duration: number;
  playing: boolean;
  playbackSpeed: number;
  autoOrbit: boolean;
  showGrid: boolean;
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

export type StudioRoute = "studio" | "replay" | "settings";
export type ThemePreference = "dark" | "light" | "system";

const DEFAULT_SNAPSHOT: StudioSnapshot = {
  files: [],
  activeFile: 0,
  activeDmk: 0,
  activeWorld: -1,
  worldBinding: "empty",
  source: "",
  simTime: 0,
  duration: 12,
  playing: false,
  playbackSpeed: 1.0,
  autoOrbit: true,
  showGrid: true,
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
const _snap = signal<StudioSnapshot>(_initial);
const _files = signal<FileSummary[]>(_initial.files);
const _activeFile = signal<number>(_initial.activeFile);
const _activeDmk = signal<number>(_initial.activeDmk);
const _activeWorld = signal<number>(_initial.activeWorld);
const _worldBinding = signal<WorldBindingKind>(_initial.worldBinding);
const _source = signal<string>(_initial.source);
const _diagnostics = signal<CompileDiag[]>(_initial.diagnostics);
const _frameTick = signal(0);
const _route = signal<StudioRoute>("studio");
const _themePref = signal<ThemePreference>("dark");
const _fileTreeOpen = signal(true);
const _fileTreeWidth = signal(216);
const _editorOpen = signal(true);
const _playerOpen = signal(true);
const _editorWidth = signal(380);
const _showExecWidget = signal(true);
const _showSandboxWidget = signal(true);
const _showTimeline = signal(true);
const _saveNotice = signal("");
let _tickerStarted = false;

function syncWorkspaceSignals(next: StudioSnapshot) {
  const prevFiles = _files();
  const filesChanged =
    prevFiles.length !== next.files.length ||
    prevFiles.some(
      (f, i) =>
        f.name !== next.files[i].name ||
        f.kind !== next.files[i].kind ||
        f.dirty !== next.files[i].dirty ||
        f.lines !== next.files[i].lines,
    );
  if (filesChanged) _files.set(next.files);
  if (_activeFile() !== next.activeFile) _activeFile.set(next.activeFile);
  if (_activeDmk() !== next.activeDmk) _activeDmk.set(next.activeDmk);
  if (_activeWorld() !== next.activeWorld) _activeWorld.set(next.activeWorld);
  if (_worldBinding() !== next.worldBinding)
    _worldBinding.set(next.worldBinding);
  if (_source() !== next.source) _source.set(next.source);

  const prevDiags = _diagnostics();
  const diagsChanged =
    prevDiags.length !== next.diagnostics.length ||
    prevDiags.some(
      (d, i) =>
        d.line !== next.diagnostics[i].line ||
        d.message !== next.diagnostics[i].message,
    );
  if (diagsChanged) _diagnostics.set(next.diagnostics);
}

/** Starts the single 30 FPS deterministic simulation ticker once. */
export function startStudioTicker() {
  if (_tickerStarted) return;
  _tickerStarted = true;
  setInterval(() => {
    KisekiStudio.tick(0.033);
    _frameTick.set(_frameTick() + 1);
    _snap.set(readSnapshot());
  }, 33);
}

function refresh() {
  const next = readSnapshot();
  _frameTick.set(_frameTick() + 1);
  _snap.set(next);
  syncWorkspaceSignals(next);
}

// Tracked read-only accessors
export const studioSnap = () => _snap();
export const workspaceFiles = () => _files();
export const activeFileIndex = () => _activeFile();
export const activeDmkIndex = () => _activeDmk();
export const activeWorldIndex = () => _activeWorld();
export const worldBindingSource = () => _worldBinding();
export const activeDmkSource = () => _source();
export const activeDiagnostics = () => _diagnostics();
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

// Navigation & widget layout actions
export function navigateTo(route: StudioRoute) {
  _route.set(route);
}

export function setThemePreference(pref: ThemePreference) {
  _themePref.set(pref);
  setColorScheme(pref);
}

export function toggleLightDarkTheme() {
  const next: ThemePreference = colorScheme() === "dark" ? "light" : "dark";
  setThemePreference(next);
}

export function toggleFileTreePanel() {
  _fileTreeOpen.set(!_fileTreeOpen());
}

export function setFileTreeOpen(open: boolean) {
  if (open && _fileTreeWidth() > 260) {
    _fileTreeWidth.set(216);
  }
  _fileTreeOpen.set(open);
  if (!open && !_editorOpen() && !_playerOpen()) {
    _editorOpen.set(true);
  }
}

export function setFileTreeWidth(width: number) {
  _fileTreeWidth.set(Math.max(150, width));
}

export function toggleEditorPanel() {
  setEditorOpen(!_editorOpen());
}

export function setEditorOpen(open: boolean) {
  if (open) {
    if (_fileTreeWidth() > 260) _fileTreeWidth.set(216);
    if (_editorWidth() > 560) _editorWidth.set(400);
  }
  _editorOpen.set(open);
  if (!open && !_fileTreeOpen() && !_playerOpen()) {
    _playerOpen.set(true);
  }
}

export function togglePlayerPanel() {
  setPlayerOpen(!_playerOpen());
}

export function setPlayerOpen(open: boolean) {
  if (open) {
    if (_fileTreeWidth() > 260) _fileTreeWidth.set(216);
    if (_editorWidth() > 520) _editorWidth.set(400);
  }
  _playerOpen.set(open);
  if (!open && !_fileTreeOpen() && !_editorOpen()) {
    _editorOpen.set(true);
  }
}

export function setEditorPanelWidth(width: number) {
  _editorWidth.set(Math.max(220, width));
}

export function toggleExecWidget() {
  _showExecWidget.set(!_showExecWidget());
}

export function toggleSandboxWidget() {
  _showSandboxWidget.set(!_showSandboxWidget());
}

export function toggleTimelineDock() {
  _showTimeline.set(!_showTimeline());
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

export function updateDmkSource(source: string) {
  KisekiStudio.updateSource(source);
  refresh();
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
