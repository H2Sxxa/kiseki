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
export type AccelerationMode = "auto" | "cpu" | "gpu";

export interface RendererStatus {
  device: string;
  backend: string;
  computeSupported: boolean;
  path: "idle" | "cpu" | "gpu";
}

export type StudioRoute = "studio" | "docs" | "settings";
export type ThemePreference = "dark" | "light" | "system";

/** Built-in variable font identifier stored in `kiseki-studio.toml`. */
export const UI_FONT_GOOGLE_SANS_FLEX = "google-sans-flex";
/** Sentinel identifier for using the platform's default system UI font. */
export const UI_FONT_SYSTEM = "system";

export type DocGuideId = "spells" | "danmaku" | "worlds" | "rendering" | "workflow";

export interface DocGuide {
  id: DocGuideId;
  markdown: string;
}

export interface RecentWorkspace {
  name: string;
  path: string;
  exists: boolean;
}

export interface StudioSnapshot {
  revision: number;
  hasWorkspace: boolean;
  isDemoWorkspace: boolean;
  workspaceName: string;
  workspacePath: string;
  recentWorkspaces: RecentWorkspace[];
  projectRoot: string;
  mcpEnabled: boolean;
  mcpRunning: boolean;
  mcpPort: number;
  mcpAddr: string;
  mcpError: string;
  files: FileSummary[];
  assets: string[];
  dirs: string[];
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
  showEmitter: boolean;
  accelerationMode: AccelerationMode;
  rendererStatus: RendererStatus | null;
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

export interface StudioTelemetry {
  rendererStatus: RendererStatus | null;
  revision: number;
  simTime: number;
  duration: number;
  playing: boolean;
  activeUnits: number;
  wallClamped: number;
  voxelCount: number;
  lipschitzBound: number;
  entities: EntityPose[];
  activeLines: ActiveLine[];
  mcpEnabled: boolean;
  mcpRunning: boolean;
  mcpPort: number;
  mcpAddr: string;
  mcpError: string;
}

export interface PersistedStudioConfig {
  general?: {
    theme?: string;
    locale?: string;
    ui_font?: string;
    ui_fallback_font?: string;
  };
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
  kind:
    | "snippet"
    | "keyword"
    | "function"
    | "reference"
    | "variable"
    | "field"
    | "property"
    | "text";
  detail?: string | null;
  documentation?: string | null;
  insertText?: string | null;
}

export interface RichHoverDoc {
  badge: string;
  signature: string;
  summary: string;
  params: { name: string; desc: string }[];
  example?: string | null;
}

export interface LspDefinitionTarget {
  fileIndex: number;
  line: number;
  col: number;
}

export const DEFAULT_SNAPSHOT: StudioSnapshot = {
  revision: 0,
  hasWorkspace: false,
  isDemoWorkspace: true,
  workspaceName: "Demo",
  workspacePath: "",
  recentWorkspaces: [],
  projectRoot: ".",
  mcpEnabled: false,
  mcpRunning: false,
  mcpPort: 47321,
  mcpAddr: "127.0.0.1:47321",
  mcpError: "",
  files: [],
  assets: [],
  dirs: [],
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
  showEmitter: true,
  accelerationMode: "auto",
  rendererStatus: null,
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
  kirVersion: "—",
  worldName: "arena_demo",
  diagnostics: [],
  activeLines: [],
  replayMarkers: [],
};
