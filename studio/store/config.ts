import { signal } from "nsh";
import { KisekiStudio } from "kiseki-studio-native";
import type { PersistedStudioConfig, ThemePreference } from "./types";

export const storageError = signal("");

export function reportStorageError(message: string) {
  if (message) storageError.set(message);
}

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

/** Persists UI-owned configuration sections (`general`, `editor`, `widgets`) to `kiseki-studio.toml`. */
export function savePersistedUiConfig(payload: PersistedStudioConfig): void {
  reportStorageError(KisekiStudio.saveUiConfigJson(JSON.stringify(payload)));
}
