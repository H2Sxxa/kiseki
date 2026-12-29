import { computed, keymap, Text, untracked, View } from "nsh";
import { t } from "nsh/i18n";
import type {
  EditorDecoration,
  EditorDiagnostic,
} from "nsh/base";
import { Button, Card, Divider, Icon, Tooltip } from "nsh-m3";
import { AUTO_AWESOME, CODE, PUBLIC } from "nsh-m3/icons/outlined";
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
  getLspDefinition,
  getLspHoverDoc,
  getLspParamHints,
  getLspSemanticTokens,
  editorSyntaxVersion,
  isCompilePending,
  saveActiveDmkFile,
  selectDmkFile,
  updateDmkSource,
  worldBindingSource,
  workspaceFiles,
} from "../store/studioStore";
import { CodeEditor, studioTokens } from "../ui";

/** Focused `.dmk` / `.world` code editor panel powered directly by `kiseki-lsp` (semantic tokens, completions, multi-line diagnostics). */
export function DmkWorkspacePanel() {
  keymap.bind("mod+s", saveActiveDmkFile);

  const syntaxDecorations = computed(() => {
    editorSyntaxVersion();
    const tokens: EditorDecoration[] = getLspSemanticTokens().map((token) => ({
      range: {
        start: { line: token.line, column: token.startCol },
        end: { line: token.line, column: token.endCol },
      },
      token: token.token,
    }));
    if (editorParamHints()) {
      for (const hint of getLspParamHints()) {
        tokens.push({
          range: {
            start: { line: hint.line, column: hint.startCol },
            end: { line: hint.line, column: hint.endCol },
          },
          label: hint.label,
          labelClass: "text-[#8b95a5]",
        });
      }
    }
    return tokens;
  });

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

  const diagnostics = computed<EditorDiagnostic[]>(() => {
    const errors = activeDiagnostics();
    if (!errors.length) return [];
    const lines = untracked(activeDmkSource).split("\n");
    const active = workspaceFiles()[activeFileIndex()];
    const diagSource =
      active?.kind === "world"
        ? "kiseki-world"
        : active?.kind === "wgsl"
          ? "wgpu-wgsl"
          : "kiseki-dsl";
    return errors.map((d): EditorDiagnostic => {
      const text = lines[d.line] ?? "";
      const startCol = text.length - text.trimStart().length;
      const endCol = Math.max(startCol + 1, text.length);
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
  });

  return (
    <Card
      variant="filled"
      containerColor="surface"
      shape="none"
      elevation={0}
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
              source={
                workspaceFiles()[activeFileIndex()]?.kind === "world"
                  ? PUBLIC
                  : workspaceFiles()[activeFileIndex()]?.kind === "wgsl"
                    ? AUTO_AWESOME
                    : CODE
              }
              size={16}
              class="text-m3-primary"
            />
            <Text
              class="truncate text-m3-on-surface"
              style={{
                fontSize: 12.5,
                fontWeight: "600",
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
            const bindingTip = !isWorldOpen
              ? t(`world.binding.${worldBindingSource()}`)
              : undefined;

            const btn = (
              <Button
                variant="tonal"
                size={24}
                leadingIcon={
                  <Icon
                    source={isWorldOpen ? CODE : PUBLIC}
                    size={14}
                  />
                }
                label={paired ? paired.name : t("world.empty")}
                disabled={!paired}
                onPress={() => {
                  if (pairedIdx >= 0 && pairedIdx !== activeFileIndex()) {
                    selectDmkFile(pairedIdx);
                  }
                }}
              />
            );
            return bindingTip ? (
              <Tooltip text={bindingTip} placement="bottom">
                {btn}
              </Tooltip>
            ) : (
              btn
            );
          }}
        </View>

        {() => {
          if (isCompilePending()) {
            return (
              <Text class="text-m3-on-surface-variant" style={{ fontSize: 11 }}>
                {t("editor.pending")}
              </Text>
            );
          }
          const diags = activeDiagnostics();
          if (diags.length === 0) return null;
          return (
            <Text style={{ fontSize: 11, color: studioTokens().status.danger }}>
              {t("editor.errorCount", { count: diags.length })}
            </Text>
          );
        }}
      </View>

      <Divider />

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
        getDefinition={(line, col) => getLspDefinition(line, col)}
        activeFileIndex={activeFileIndex()}
        onNavigateDefinition={(target) => selectDmkFile(target.fileIndex)}
        onChange={updateDmkSource}
      />
    </Card>
  );
}
