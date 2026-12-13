import { Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { t } from "nsh/i18n";
import type {
  EditorDecoration,
  EditorDiagnostic,
} from "nsh/base";
import { Icon } from "nsh-icon";
import { FileCode, Globe, Sparkles } from "nsh-icon-lucide";
import {
  activeDiagnostics,
  activeDmkIndex,
  activeDmkSource,
  activeExecLines,
  activeFileIndex,
  activeWorldIndex,
  editorFontSize,
  editorIndentGuides,
  editorLineNumbers,
  editorLiveExecHighlight,
  editorParamHints,
  editorSoftWrap,
  getLspCompletions,
  getLspHoverDoc,
  getLspParamHints,
  getLspSemanticTokens,
  saveNoticeText,
  selectDmkFile,
  studioSnap,
  updateDmkSource,
  worldBindingSource,
  workspaceFiles,
} from "../store/studioStore";
import {
  CodeEditor,
  iconClass,
  STUDIO_RADIUS,
  studioTokens,
  Surface,
} from "../ui";

/** Focused `.dmk` / `.world` code editor panel powered directly by `kiseki-lsp` (semantic tokens, completions, multi-line diagnostics). */
export function DmkWorkspacePanel() {
  let cachedTokensSrc = "";
  let cachedTokensFile = -1;
  let cachedShowHints = true;
  let cachedTokens: EditorDecoration[] = [];

  const syntaxDecorations = (): EditorDecoration[] => {
    const src = activeDmkSource();
    const fileIdx = activeFileIndex();
    const showHints = editorParamHints();
    if (
      src !== cachedTokensSrc ||
      fileIdx !== cachedTokensFile ||
      showHints !== cachedShowHints
    ) {
      cachedTokensSrc = src;
      cachedTokensFile = fileIdx;
      cachedShowHints = showHints;
      const semanticDecos: EditorDecoration[] = getLspSemanticTokens().map(
        (tok) => ({
          range: {
            start: { line: tok.line, column: tok.startCol },
            end: { line: tok.line, column: tok.endCol },
          },
          token: tok.token,
        }),
      );
      const hintDecos: EditorDecoration[] = showHints
        ? getLspParamHints().map((h) => ({
            range: {
              start: { line: h.line, column: h.startCol },
              end: { line: h.line, column: h.endCol },
            },
            label: h.label,
            labelClass: "text-[#8b95a5]",
          }))
        : [];
      cachedTokens = [...semanticDecos, ...hintDecos];
    }
    return cachedTokens;
  };

  const lineBounds = (source: string, line0: number): [number, number] => {
    const lines = source.split("\n");
    const text = lines[line0] ?? "";
    const trimmed = text.trimStart();
    const startCol = text.length - trimmed.length;
    const endCol = Math.max(startCol + 1, text.length);
    return [startCol, endCol];
  };

  const decorations = (): EditorDecoration[] => {
    const execDecos: EditorDecoration[] = editorLiveExecHighlight()
      ? activeExecLines().map((item, idx) => {
          const line0 = Math.max(0, item.line - 1);
          return {
            range: {
              start: { line: line0, column: 0 },
              end: { line: line0, column: 0 },
            },
            lineStyle: {
              backgroundColor:
                idx === 0
                  ? studioTokens().status.execPrimaryLine
                  : studioTokens().status.execSecondaryLine,
            },
            gutter: {
              style: { backgroundColor: item.dotColor },
            },
          };
        })
      : [];

    const errDecos: EditorDecoration[] = activeDiagnostics().map((d) => ({
      range: {
        start: { line: d.line, column: 0 },
        end: { line: d.line, column: 0 },
      },
      lineStyle: {
        backgroundColor: studioTokens().status.dangerContainer,
      },
      gutter: {
        style: { backgroundColor: studioTokens().status.danger },
      },
    }));

    const gutterAnchor: EditorDecoration = {
      range: {
        start: { line: 0, column: 0 },
        end: { line: 0, column: 0 },
      },
      gutter: {
        style: { backgroundColor: "transparent" },
      },
    };

    return [gutterAnchor, ...syntaxDecorations(), ...execDecos, ...errDecos];
  };

  const diagnostics = (): EditorDiagnostic[] => {
    const src = activeDmkSource();
    const active = workspaceFiles()[activeFileIndex()];
    const diagSource =
      active?.kind === "world"
        ? "kiseki-world"
        : active?.kind === "wgsl"
          ? "wgpu-wgsl"
          : "kiseki-dsl";
    return activeDiagnostics().map((d) => {
      const [startCol, endCol] = lineBounds(src, d.line);
      return {
        range: {
          start: { line: d.line, column: startCol },
          end: { line: d.line, column: endCol },
        },
        severity: "error",
        message: d.message,
        source: diagSource,
      };
    });
  };

  return (
    <Surface
      variant="panel"
      style={{
        flex: 1,
        overflow: "hidden",
      }}
    >
      {/* Active File Breadcrumb Header */}
      <View
        style={{
          height: 36,
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          paddingLeft: 12,
          paddingRight: 14,
        }}
      >
        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            gap: 8,
            flex: 1,
            minWidth: 0,
            overflow: "hidden",
          }}
        >
          <View style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
            <Icon
              icon={
                workspaceFiles()[activeFileIndex()]?.kind === "world"
                  ? Globe
                  : workspaceFiles()[activeFileIndex()]?.kind === "wgsl"
                    ? Sparkles
                    : FileCode
              }
              size={14}
              strokeWidth={1.8}
              class={iconClass("primary")}
            />
            <Text
              class="truncate"
              style={{
                fontSize: 12.5,
                fontWeight: "600",
                color: studioTokens().text.primary,
              }}
            >
              {() => {
                const f = workspaceFiles()[activeFileIndex()];
                return f ? (f.dirty ? `${f.name} •` : f.name) : "untitled.dmk";
              }}
            </Text>
          </View>

          {/* Paired active .world / .dmk quick-switch pill */}
          {() => {
            const files = workspaceFiles();
            const cur = files[activeFileIndex()];
            const isWorldOpen = cur?.kind === "world";
            const pairedIdx = isWorldOpen
              ? activeDmkIndex()
              : activeWorldIndex();
            const paired = pairedIdx >= 0 ? files[pairedIdx] : undefined;
            const bindingTag = !isWorldOpen
              ? t(`world.binding.${worldBindingSource()}`)
              : null;

            return (
              <BaseButton
                onPress={() => {
                  if (pairedIdx >= 0 && pairedIdx !== activeFileIndex()) {
                    selectDmkFile(pairedIdx);
                  }
                }}
                style={{
                  height: 22,
                  paddingLeft: 7,
                  paddingRight: 7,
                  borderRadius: STUDIO_RADIUS.sm,
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 5,
                  backgroundColor: studioTokens().surface.high,
                  flexShrink: 1,
                  minWidth: 0,
                }}
              >
                <Icon
                  icon={isWorldOpen ? FileCode : Globe}
                  size={11.5}
                  strokeWidth={1.8}
                  class={
                    paired ? iconClass("secondary") : iconClass("muted")
                  }
                />
                <Text
                  class="truncate"
                  style={{
                    fontSize: 10.5,
                    color: paired
                      ? studioTokens().text.secondary
                      : studioTokens().text.muted,
                  }}
                >
                  {paired
                    ? bindingTag
                      ? `${paired.name} · ${bindingTag}`
                      : paired.name
                    : t("world.empty")}
                </Text>
              </BaseButton>
            );
          }}
        </View>

        <Text
          style={{
            fontSize: 11,
            color:
              activeDiagnostics().length > 0
                ? studioTokens().status.danger
                : studioTokens().text.muted,
          }}
        >
          {() => {
            const note = saveNoticeText();
            if (note) return note === "Saved" ? t("editor.saved") : note;
            const diags = activeDiagnostics();
            return diags.length > 0
              ? t("editor.errorCount", { count: diags.length })
              : t("editor.ok", { version: studioSnap().kirVersion });
          }}
        </Text>
      </View>

      {/* Native Ropey Code Editor with Custom Semantic Tokens, Completion & Same-Line Error Lens */}
      <CodeEditor
        value={activeDmkSource()}
        fontSize={editorFontSize()}
        softWrap={editorSoftWrap()}
        lineNumbers={editorLineNumbers()}
        indentGuides={editorIndentGuides()}
        decorations={decorations()}
        diagnostics={diagnostics()}
        getCompletions={(req) =>
          getLspCompletions(req.position.line, req.position.column)
        }
        getHover={(line, col) => getLspHoverDoc(line, col)}
        onChange={updateDmkSource}
      />
    </Surface>
  );
}
