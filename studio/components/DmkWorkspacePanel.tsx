import { Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { t } from "nsh/i18n";
import type {
  EditorBlock,
  EditorDecoration,
  EditorDiagnostic,
} from "nsh/base";
import { Icon } from "nsh-icon";
import { CircleAlert, FileCode, Globe } from "nsh-icon-lucide";
import {
  activeDiagnostics,
  activeDmkIndex,
  activeDmkSource,
  activeFileIndex,
  activeWorldIndex,
  saveNoticeText,
  selectDmkFile,
  studioSnap,
  updateDmkSource,
  worldBindingSource,
  workspaceFiles,
} from "../store/studioStore";
import { CodeEditor, iconClass, STUDIO_RADIUS, studioTokens, Surface } from "../ui";

/** Focused `.dmk` code editor panel with live execution highlights and line-level inline diagnostics. */
export function DmkWorkspacePanel() {
  const lineBounds = (source: string, line0: number): [number, number] => {
    const lines = source.split("\n");
    const text = lines[line0] ?? "";
    const trimmed = text.trimStart();
    const startCol = text.length - trimmed.length;
    const endCol = Math.max(startCol + 1, text.length);
    return [startCol, endCol];
  };

  const decorations = (): EditorDecoration[] => {
    const s = studioSnap();
    const execDecos: EditorDecoration[] = s.activeLines.map((item, idx) => {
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
    });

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

    return [gutterAnchor, ...execDecos, ...errDecos];
  };

  const diagnostics = (): EditorDiagnostic[] => {
    const src = activeDmkSource();
    const active = workspaceFiles()[activeFileIndex()];
    const diagSource = active?.kind === "world" ? "kiseki-world" : "kiseki-dsl";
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

  const errorBlocks = (): EditorBlock[] =>
    activeDiagnostics().map((d, idx) => ({
      id: `diag-${d.line}-${idx}`,
      line: d.line,
      placement: "below",
      height: 26,
    }));

  const renderErrorBlock = (block: EditorBlock) => {
    const diag = activeDiagnostics().find((d) => d.line === block.line);
    return (
      <View
        style={{
          flex: 1,
          flexDirection: "row",
          alignItems: "center",
          gap: 6,
          paddingLeft: 12,
          paddingRight: 10,
          backgroundColor: studioTokens().status.dangerContainer,
        }}
      >
        <Icon
          icon={CircleAlert}
          size={12}
          strokeWidth={2}
          class={iconClass("danger")}
        />
        <Text style={{ fontSize: 11, color: studioTokens().status.danger }}>
          {diag ? diag.message : ""}
        </Text>
      </View>
    );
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

      {/* Native Ropey Code Editor with Line-Level Inline Error Blocks */}
      <CodeEditor
        value={activeDmkSource()}
        decorations={decorations()}
        diagnostics={diagnostics()}
        blocks={errorBlocks()}
        renderBlock={renderErrorBlock}
        onChange={updateDmkSource}
      />
    </Surface>
  );
}
