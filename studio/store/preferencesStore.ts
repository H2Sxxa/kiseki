import {
  batch,
  colorScheme,
  computed,
  LayoutAnimation,
  locale,
  setColorScheme,
  signal,
} from "nsh";
import { setLocale } from "nsh/i18n";
import { M3 } from "nsh-m3";
import {
  loadPersistedConfig,
  parseThemePreference,
  parseUiFallbackFontPreference,
  parseUiFontPreference,
  savePersistedUiConfig,
} from "./config";
import type { StudioRoute, ThemePreference } from "./types";

const _cfg = loadPersistedConfig();
const _initialTheme = parseThemePreference(_cfg.general?.theme);
const _initialUiFont = parseUiFontPreference(_cfg.general?.ui_font);
const _initialUiFallbackFont = parseUiFallbackFontPreference(
  _cfg.general?.ui_fallback_font,
);

// Private fine-grained UI preference & layout signals
const _route = signal<StudioRoute>("studio");
const _themePref = signal<ThemePreference>(_initialTheme);
const _uiFont = signal<string>(_initialUiFont);
const _uiFallbackFont = signal<string>(_initialUiFallbackFont);
const _fileTreeOpen = signal(_cfg.widgets?.file_tree ?? true);
const _fileTreeWidth = signal(216);
const _editorOpen = signal(_cfg.widgets?.editor ?? true);
const _playerOpen = signal(_cfg.widgets?.player ?? true);
const _editorWidth = signal(380);
const _showExecWidget = signal(_cfg.widgets?.exec_overlay ?? false);
const _showSandboxWidget = signal(_cfg.widgets?.sandbox_overlay ?? false);
const _showTimeline = signal(_cfg.widgets?.timeline ?? true);

const _editorAutoSave = signal(_cfg.editor?.auto_save ?? true);
const _editorFontSize = signal(_cfg.editor?.font_size ?? 12);
const _editorSoftWrap = signal(_cfg.editor?.soft_wrap ?? false);
const _editorLineNumbers = signal(_cfg.editor?.line_numbers ?? true);
const _editorIndentGuides = signal(_cfg.editor?.indent_guides ?? false);
const _editorLiveExecHighlight = signal(_cfg.editor?.live_exec_highlight ?? true);
const _editorParamHints = signal(_cfg.editor?.param_hints ?? true);

/** Cached derived dark-mode flag (notifies dependents only when dark/light flips). */
const _isDarkTheme = computed(() => colorScheme() === "dark");

function persistUiConfig() {
  savePersistedUiConfig({
    general: {
      theme: _themePref(),
      locale: locale(),
      ui_font: _uiFont(),
      ui_fallback_font: _uiFallbackFont(),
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
  });
}

/** Applies initial persisted theme and locale on startup. */
export function applyInitialPreferences() {
  setColorScheme(_initialTheme);
  if (_cfg.general?.locale) {
    setLocale(_cfg.general.locale);
  }
}

// Tracked read-only accessors
export const activeRoute = () => _route();
export const themePreference = () => _themePref();
export const uiFontPreference = () => _uiFont();
export const uiFallbackFontPreference = () => _uiFallbackFont();
export const isDarkTheme = () => _isDarkTheme();
export const isFileTreeOpen = () => _fileTreeOpen();
export const fileTreeWidth = () => _fileTreeWidth();
export const isEditorOpen = () => _editorOpen();
export const isPlayerOpen = () => _playerOpen();
export const editorPanelWidth = () => _editorWidth();
export const isExecWidgetVisible = () => _showExecWidget();
export const isSandboxWidgetVisible = () => _showSandboxWidget();
export const isTimelineVisible = () => _showTimeline();

export const editorAutoSave = () => _editorAutoSave();
export const editorFontSize = () => _editorFontSize();
export const editorSoftWrap = () => _editorSoftWrap();
export const editorLineNumbers = () => _editorLineNumbers();
export const editorIndentGuides = () => _editorIndentGuides();
export const editorLiveExecHighlight = () => _editorLiveExecHighlight();
export const editorParamHints = () => _editorParamHints();

// Editor preference actions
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

// Navigation, theme, and widget layout actions
export function navigateTo(route: StudioRoute) {
  _route.set(route);
}

export function persistThemePreference(pref: ThemePreference) {
  if (_themePref() === pref) return;
  _themePref.set(pref);
  persistUiConfig();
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

export function setUiFontPreference(nextFont: string) {
  const normalized = parseUiFontPreference(nextFont);
  if (_uiFont() === normalized) return;
  _uiFont.set(normalized);
  persistUiConfig();
}

export function setUiFallbackFontPreference(nextFont: string) {
  const normalized = parseUiFallbackFontPreference(nextFont);
  if (_uiFallbackFont() === normalized) return;
  _uiFallbackFont.set(normalized);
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
  LayoutAnimation.configureNext(M3.layoutSpring("defaultSpatial"));
  batch(() => {
    if (open && _fileTreeWidth() > 260) {
      _fileTreeWidth.set(216);
    }
    _fileTreeOpen.set(open);
    if (!open && !_editorOpen() && !_playerOpen()) {
      _editorOpen.set(true);
    }
  });
  persistUiConfig();
}

export function setFileTreeWidth(width: number) {
  _fileTreeWidth.set(Math.max(150, width));
}

export function toggleEditorPanel() {
  setEditorOpen(!_editorOpen());
}

export function setEditorOpen(open: boolean) {
  LayoutAnimation.configureNext(M3.layoutSpring("defaultSpatial"));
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
  LayoutAnimation.configureNext(M3.layoutSpring("defaultSpatial"));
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
  LayoutAnimation.configureNext(M3.layoutSpring("defaultSpatial"));
  _showExecWidget.set(!_showExecWidget());
  persistUiConfig();
}

export function toggleSandboxWidget() {
  LayoutAnimation.configureNext(M3.layoutSpring("defaultSpatial"));
  _showSandboxWidget.set(!_showSandboxWidget());
  persistUiConfig();
}

export function toggleTimelineDock() {
  _showTimeline.set(!_showTimeline());
  persistUiConfig();
}
