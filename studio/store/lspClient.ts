import { KisekiStudio } from "kiseki-studio-native";
import type {
  LspCompletionItem,
  ParamHintSpan,
  RichHoverDoc,
  SemanticTokenSpan,
} from "./types";

/** Fetches semantic highlight spans for the active editor buffer from `kiseki-lsp`. */
export function getLspSemanticTokens(): SemanticTokenSpan[] {
  try {
    return JSON.parse(KisekiStudio.semanticTokensJson()) as SemanticTokenSpan[];
  } catch {
    return [];
  }
}

/** Fetches inline parameter label spans for the active editor buffer from `kiseki-lsp`. */
export function getLspParamHints(): ParamHintSpan[] {
  try {
    return JSON.parse(KisekiStudio.paramHintsJson()) as ParamHintSpan[];
  } catch {
    return [];
  }
}

/** Fetches structured hover documentation at `(line, column)` from `kiseki-lsp`. */
export function getLspHoverDoc(
  line: number,
  column: number,
): RichHoverDoc | null {
  try {
    const raw = KisekiStudio.hoverJson(line, column);
    if (!raw) return null;
    return JSON.parse(raw) as RichHoverDoc;
  } catch {
    return null;
  }
}

/** Fetches context-aware completions at `(line, column)` from `kiseki-lsp`. */
export function getLspCompletions(
  line: number,
  column: number,
): LspCompletionItem[] {
  try {
    return JSON.parse(
      KisekiStudio.completionsJson(line, column),
    ) as LspCompletionItem[];
  } catch {
    return [];
  }
}
