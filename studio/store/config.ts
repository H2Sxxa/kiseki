import { reportStorageError } from "./toastStore";
import { KisekiStudio } from "kiseki-studio-native";
import {
  UI_FONT_GOOGLE_SANS_FLEX,
  UI_FONT_SYSTEM,
  type PersistedStudioConfig,
  type ThemePreference,
} from "./types";

/** Loads unified `kiseki-studio.toml` preferences from the native host. */
export function loadPersistedConfig(): PersistedStudioConfig {
  try {
    return JSON.parse(KisekiStudio.loadConfigJson()) as PersistedStudioConfig;
  } catch {
    return {};
  }
}

/** Validates a persisted theme tag, falling back to `"dark"`. */
export function parseThemePreference(raw: string | undefined): ThemePreference {
  if (raw === "light" || raw === "system" || raw === "dark") return raw;
  return "dark";
}

/** Validates a persisted UI font preference, falling back to the built-in Google Sans Flex font. */
export function parseUiFontPreference(raw: string | undefined): string {
  const trimmed = raw?.trim();
  return trimmed ? trimmed : UI_FONT_GOOGLE_SANS_FLEX;
}

/** Validates a persisted fallback (CJK) font preference, falling back to `"system"`. */
export function parseUiFallbackFontPreference(raw: string | undefined): string {
  const trimmed = raw?.trim();
  return trimmed ? trimmed : UI_FONT_SYSTEM;
}

/** Persists UI-owned configuration sections (`general`, `editor`, `widgets`) to `kiseki-studio.toml`. */
export function savePersistedUiConfig(payload: PersistedStudioConfig): void {
  reportStorageError(KisekiStudio.saveUiConfigJson(JSON.stringify(payload)));
}
