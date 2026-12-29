import { KisekiStudio } from "kiseki-studio-native";
import type {
  DocGuide,
  LspCompletionItem,
  LspDefinitionTarget,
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

/** Resolves Go-to-Definition at `(line, column)` across the workspace from `kiseki-lsp`. */
export function getLspDefinition(
  line: number,
  column: number,
): LspDefinitionTarget | null {
  try {
    const raw = KisekiStudio.definitionJson(line, column);
    if (!raw) return null;
    return JSON.parse(raw) as LspDefinitionTarget;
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

let _cachedGuides: DocGuide[] | null = null;

/** Returns the built-in Kiseki reference guides embedded in `kiseki-studio-native`. */
export function getBuiltinGuides(): DocGuide[] {
  if (_cachedGuides !== null) return _cachedGuides;
  try {
    _cachedGuides = JSON.parse(KisekiStudio.guidesJson()) as DocGuide[];
    return _cachedGuides;
  } catch {
    return [];
  }
}

/** Fetches semantic highlight spans for a standalone `.dmk`, `.world`, or `.wgsl` code snippet. */
export function highlightCodeSnippet(
  source: string,
  lang: string,
): SemanticTokenSpan[] {
  try {
    return JSON.parse(
      KisekiStudio.highlightSnippetJson(source, lang),
    ) as SemanticTokenSpan[];
  } catch {
    return [];
  }
}
