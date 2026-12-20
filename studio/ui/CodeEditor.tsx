import { keymap, signal, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Editor, Input } from "nsh/base";
import type {
  EditorBlock,
  EditorCompletionItem,
  EditorCompletionRequest,
  EditorDecoration,
  EditorDiagnostic,
  EditorRef,
  EditorSearchResult,
} from "nsh/base";
import { t } from "nsh/i18n";
import { Button, Icon, IconButton } from "nsh-m3";
import {
  CHEVRON_RIGHT,
  CLOSE,
  ERROR,
  EXPAND_LESS,
  EXPAND_MORE,
  FIND_REPLACE,
  SWAP_HORIZ,
} from "nsh-m3/icons/outlined";
import type { RichHoverDoc } from "../store/studioStore";
import { studioTokens } from "./theme";

export interface CodeEditorProps {
  value: string;
  fontSize?: number;
  softWrap?: boolean;
  lineNumbers?: boolean;
  indentGuides?: boolean;
  decorations: EditorDecoration[];
  diagnostics: EditorDiagnostic[];
  blocks?: EditorBlock[];
  renderBlock?: (block: EditorBlock) => JSX.Element;
  getCompletions?: (req: EditorCompletionRequest) => EditorCompletionItem[];
  getHover?: (line: number, column: number) => RichHoverDoc | null;
  onChange: (value: string) => void;
}

interface HoverCardState {
  line: number;
  col: number;
  doc: RichHoverDoc | null;
  errors: string[];
}

/** Styled `.dmk` / `.world` code editor wrapping `nsh/base` `Editor` with semantic tokens, completion, hover docs & same-line Error Lens. */
export function CodeEditor(props: CodeEditorProps) {
  const fontSize = () => props.fontSize ?? 12;
  const lineHeight = () => Math.round(fontSize() * 1.58);
  const scrollY = signal(0);
  const editorHeight = signal(480);
  const hoverCard = signal<HoverCardState | null>(null);
  const findOpen = signal(false);
  const replaceOpen = signal(false);
  const findQuery = signal("");
  const replaceText = signal("");
  const findCase = signal(false);
  const searchResult = signal<EditorSearchResult>({ count: 0, current: null });
  let hoverAnchor: { x: number; y: number } | null = null;
  let lastMouse: { x: number; y: number } | null = null;
  let editorRef: EditorRef | null = null;

  const dismissHover = () => {
    hoverAnchor = null;
    hoverCard.set(null);
  };

  const closeFind = () => {
    findOpen.set(false);
    replaceOpen.set(false);
    editorRef?.focus();
  };

  keymap.bind("mod+f", () => {
    dismissHover();
    findOpen.set(true);
  });

  keymap.bind("ctrl+h", () => {
    dismissHover();
    findOpen.set(true);
    replaceOpen.set(true);
  });

  keymap.bind("escape", () => {
    if (findOpen()) {
      closeFind();
    }
  });

  keymap.bind("f3", () => {
    if (findOpen() && findQuery().length > 0) {
      editorRef?.run("findNext");
    }
  });

  keymap.bind("shift+f3", () => {
    if (findOpen() && findQuery().length > 0) {
      editorRef?.run("findPrevious");
    }
  });

  return (
    <View
      onLayout={({ bounds }) => {
        editorHeight.set(bounds.size.height);
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape" && findOpen()) {
          closeFind();
        }
      }}
      onMouseMove={(e) => {
        lastMouse = e.pagePosition;
        if (hoverAnchor) {
          const dx = e.pagePosition.x - hoverAnchor.x;
          const dy = e.pagePosition.y - hoverAnchor.y;
          if (dx * dx + dy * dy > 16 * 16) {
            dismissHover();
          }
        }
      }}
      onMouseLeave={dismissHover}
      onMouseUp={dismissHover}
      style={{
        flex: 1,
        marginLeft: 8,
        marginRight: 8,
        marginBottom: 8,
        borderRadius: 9,
        backgroundColor: studioTokens().surface.dim,
        overflow: "hidden",
      }}
    >
      <Editor
        ref={(r) => {
          editorRef = r;
        }}
        value={props.value}
        language="rust"
        highlighting={false}
        fontSize={fontSize()}
        lineHeight={lineHeight()}
        lineNumbers={props.lineNumbers ?? true}
        softWrap={props.softWrap ?? false}
        gutterDecorationsWidth={3}
        indentGuides={props.indentGuides ?? false}
        folding={false}
        search={
          findOpen() && findQuery().length > 0
            ? { query: findQuery(), caseSensitive: findCase() }
            : null
        }
        onSearchChange={({ result }) => {
          searchResult.set(result);
        }}
        onFindWithSelection={({ query }) => {
          if (query) findQuery.set(query);
          dismissHover();
          findOpen.set(true);
        }}
        completion={Boolean(props.getCompletions)}
        completionTriggerCharacters={[":", "(", "@", "{", ",", "="]}
        onCompletionRequest={(req) => {
          if (!props.getCompletions || !editorRef) return;
          if (req.trigger === "typing" && req.query.length < 2) {
            editorRef.presentCompletions(req.id, [], true);
            return;
          }
          const items = props.getCompletions(req);
          editorRef.presentCompletions(req.id, items, false);
        }}
        onHover={(e) => {
          const doc = props.getHover
            ? props.getHover(e.position.line, e.position.column)
            : null;
          const errors = e.diagnostics.map((d) => d.message);
          if (!doc && errors.length === 0) {
            dismissHover();
            return;
          }
          hoverAnchor = e.pagePosition;
          lastMouse = e.pagePosition;
          hoverCard.set({
            line: e.position.line,
            col: e.range.start.column,
            doc,
            errors,
          });
        }}
        onHoverEnd={() => {
          // Ignore spurious onHoverEnd fired by decoration updates while the pointer is still stationary
          if (hoverAnchor && lastMouse) {
            const dx = lastMouse.x - hoverAnchor.x;
            const dy = lastMouse.y - hoverAnchor.y;
            if (dx * dx + dy * dy <= 14 * 14) {
              return;
            }
          }
          dismissHover();
        }}
        onScroll={({ offset }) => {
          if (Math.abs(offset.y - scrollY()) > 1) {
            scrollY.set(offset.y);
            dismissHover();
          }
        }}
        decorations={props.decorations}
        diagnostics={props.diagnostics}
        blocks={props.blocks}
        renderBlock={props.renderBlock}
        onChange={({ value }) => {
          dismissHover();
          props.onChange(value);
        }}
        style={{ flex: 1 }}
      />

      {/* Same-line Error Lens overlay (VS Code style, pointerEvents="none" so editing/selection passes through) */}
      <View
        style={{
          position: "absolute",
          top: 0,
          left: 0,
          right: 0,
          bottom: 0,
          pointerEvents: "none",
          overflow: "hidden",
        }}
      >
        {() => {
          if (props.softWrap || props.diagnostics.length === 0) return null;
          const lh = lineHeight();
          const sy = scrollY();
          const height = editorHeight();
          const charW = fontSize() * 0.58;
          const gutterW = (props.lineNumbers ?? true) ? 50 : 14;

          return props.diagnostics.map((d) => {
            const lineIdx = d.range.start.line;
            const top = lineIdx * lh - sy;
            if (top < -lh || top > height) return null;
            const lineLen = d.range.end.column;
            const leftPad = Math.round(gutterW + lineLen * charW + 12);
            const conciseMsg = d.message.replace(
              /^parse error (?:at|on) line \d+:\s*/i,
              "",
            );

            return (
              <View
                style={{
                  position: "absolute",
                  top,
                  left: leftPad,
                  right: 10,
                  height: lh,
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 5,
                  overflow: "hidden",
                }}
              >
                <Icon
                  source={ERROR}
                  size={13}
                  class="text-m3-error"
                />
                <Text
                  class="truncate"
                  style={{
                    flex: 1,
                    fontSize: Math.max(10, fontSize() - 1),
                    color: studioTokens().status.danger,
                  }}
                >
                  {conciseMsg}
                </Text>
              </View>
            );
          });
        }}
      </View>

      {/* Floating Ctrl+F / Ctrl+H Find & Replace Bar */}
      {() => {
        if (!findOpen()) return null;
        const res = searchResult();
        const matchLabel =
          findQuery().length === 0
            ? ""
            : res.count > 0 && res.current != null
              ? `${res.current + 1}/${res.count}`
              : `${res.count}`;
        return (
          <View
            captureKeys={["escape", "enter", "shift+enter"]}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                closeFind();
              } else if (e.key === "Enter" && findQuery().length > 0) {
                editorRef?.run(e.modifiers.shift ? "findPrevious" : "findNext");
              }
            }}
            style={{
              position: "absolute",
              top: 8,
              right: 12,
              flexDirection: "column",
              gap: 4,
              paddingTop: 5,
              paddingBottom: 5,
              paddingLeft: 6,
              paddingRight: 6,
              borderRadius: 8,
              borderWidth: 1,
              borderColor: studioTokens().surface.highest,
              backgroundColor: studioTokens().surface.high,
            }}
          >
            {/* Row 1: Find */}
            <View
              style={{
                flexDirection: "row",
                alignItems: "center",
                gap: 4,
              }}
            >
              <IconButton
                accessibilityLabel={t("editor.replace")}
                variant="text"
                size={26}
                onPress={() => replaceOpen.set(!replaceOpen())}
              >
                <Icon
                  source={replaceOpen() ? EXPAND_MORE : CHEVRON_RIGHT}
                  size={17}
                />
              </IconButton>
              <Input
                value={findQuery()}
                placeholder={t("editor.findPlaceholder")}
                autoFocus
                selectTextOnFocus
                submitBehavior="submit"
                onChange={({ value }) => findQuery.set(value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    closeFind();
                  } else if (e.key === "Enter" && findQuery().length > 0) {
                    editorRef?.run(
                      e.modifiers.shift ? "findPrevious" : "findNext",
                    );
                  }
                }}
                onSubmit={() => {
                  if (findQuery().length > 0) editorRef?.run("findNext");
                }}
                style={{
                  width: 156,
                  height: 24,
                  fontSize: 12,
                  color: studioTokens().text.primary,
                  backgroundColor: studioTokens().surface.dim,
                  borderRadius: 5,
                  paddingLeft: 7,
                  paddingRight: 7,
                }}
              />
              {matchLabel ? (
                <Text
                  style={{
                    fontSize: 10.5,
                    color: studioTokens().text.muted,
                    marginLeft: 2,
                    marginRight: 2,
                  }}
                >
                  {matchLabel}
                </Text>
              ) : null}
              <Button
                label="Aa"
                variant={findCase() ? "tonal" : "text"}
                size={24}
                onPress={() => findCase.set(!findCase())}
              />
              <IconButton
                accessibilityLabel="Previous match (Shift+Enter / Shift+F3)"
                variant="text"
                size={26}
                onPress={() => editorRef?.run("findPrevious")}
              >
                <Icon source={EXPAND_LESS} size={17} />
              </IconButton>
              <IconButton
                accessibilityLabel="Next match (Enter / F3)"
                variant="text"
                size={26}
                onPress={() => editorRef?.run("findNext")}
              >
                <Icon source={EXPAND_MORE} size={17} />
              </IconButton>
              <IconButton
                accessibilityLabel="Close (Esc)"
                variant="text"
                size={26}
                onPress={closeFind}
              >
                <Icon source={CLOSE} size={16} />
              </IconButton>
            </View>

            {/* Row 2: Replace (toggled via Ctrl+H or chevron) */}
            {replaceOpen() ? (
              <View
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 4,
                  paddingLeft: 26,
                }}
              >
                <Input
                  value={replaceText()}
                  placeholder={t("editor.replacePlaceholder")}
                  submitBehavior="submit"
                  onChange={({ value }) => replaceText.set(value)}
                  onKeyDown={(e) => {
                    if (e.key === "Escape") {
                      closeFind();
                    } else if (e.key === "Enter" && findQuery().length > 0) {
                      editorRef?.replace(replaceText());
                    }
                  }}
                  onSubmit={() => {
                    if (findQuery().length > 0) {
                      editorRef?.replace(replaceText());
                    }
                  }}
                  style={{
                    width: 156,
                    height: 24,
                    fontSize: 12,
                    color: studioTokens().text.primary,
                    backgroundColor: studioTokens().surface.dim,
                    borderRadius: 5,
                    paddingLeft: 7,
                    paddingRight: 7,
                  }}
                />
                <IconButton
                  accessibilityLabel={t("editor.replace")}
                  variant="text"
                  size={26}
                  onPress={() => {
                    if (findQuery().length > 0) {
                      editorRef?.replace(replaceText());
                    }
                  }}
                >
                  <Icon source={FIND_REPLACE} size={16} />
                </IconButton>
                <IconButton
                  accessibilityLabel={t("editor.replaceAll")}
                  variant="text"
                  size={26}
                  onPress={() => {
                    if (findQuery().length > 0) {
                      void editorRef?.replaceAll(replaceText());
                    }
                  }}
                >
                  <Icon source={SWAP_HORIZ} size={16} />
                </IconButton>
              </View>
            ) : null}
          </View>
        );
      }}

      {/* VS Code-style Structured Hover Documentation & Diagnostic Card */}
      {() => {
        const card = hoverCard();
        if (!card) return null;
        const lh = lineHeight();
        const sy = scrollY();
        const rowY = card.line * lh - sy;
        const gutterW = (props.lineNumbers ?? true) ? 50 : 14;
        const left = Math.max(
          10,
          Math.min(Math.round(gutterW + card.col * fontSize() * 0.58), 160),
        );
        const estHeight =
          64 +
          (card.doc?.params.length ?? 0) * 18 +
          (card.doc?.example ? 32 : 0) +
          card.errors.length * 22;
        const placeAbove = rowY + lh + estHeight > editorHeight() - 12;
        const top = placeAbove
          ? Math.max(8, rowY - estHeight - 6)
          : rowY + lh + 6;

        return (
          <View
            style={{
              position: "absolute",
              top,
              left,
              right: 12,
              maxWidth: 420,
              padding: 10,
              gap: 8,
              borderRadius: 9,
              borderWidth: 1,
              borderColor: studioTokens().surface.highest,
              backgroundColor: studioTokens().surface.high,
              pointerEvents: "none",
            }}
          >
            {card.errors.length > 0 ? (
              <View
                style={{
                  padding: 7,
                  borderRadius: 6,
                  backgroundColor: studioTokens().status.dangerContainer,
                  gap: 3,
                }}
              >
                {card.errors.map((err) => (
                  <Text
                    style={{
                      fontSize: 11,
                      color: studioTokens().status.danger,
                    }}
                  >
                    {err}
                  </Text>
                ))}
              </View>
            ) : null}

            {card.doc ? (
              <View style={{ gap: 7 }}>
                {/* Signature Header + Category Badge */}
                <View
                  style={{
                    flexDirection: "row",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 8,
                    paddingTop: 5,
                    paddingBottom: 5,
                    paddingLeft: 8,
                    paddingRight: 8,
                    borderRadius: 6,
                    backgroundColor: studioTokens().surface.dim,
                  }}
                >
                  <Text
                    style={{
                      flex: 1,
                      fontSize: 11.5,
                      fontWeight: "600",
                      color: studioTokens().accent.primary,
                    }}
                  >
                    {card.doc.signature}
                  </Text>
                  <View
                    style={{
                      paddingLeft: 6,
                      paddingRight: 6,
                      paddingTop: 1,
                      paddingBottom: 1,
                      borderRadius: 4,
                      backgroundColor: studioTokens().accent.primaryContainer,
                      flexShrink: 0,
                    }}
                  >
                    <Text
                      style={{
                        fontSize: 9.5,
                        fontWeight: "600",
                        color: studioTokens().accent.onPrimaryContainer,
                      }}
                    >
                      {card.doc.badge}
                    </Text>
                  </View>
                </View>

                {/* Summary */}
                <Text
                  style={{
                    fontSize: 11.5,
                    color: studioTokens().text.primary,
                  }}
                >
                  {card.doc.summary}
                </Text>

                {/* Parameter Breakdown */}
                {card.doc.params.length > 0 ? (
                  <View style={{ gap: 3 }}>
                    {card.doc.params.map((p) => (
                      <View
                        style={{
                          flexDirection: "row",
                          alignItems: "flex-start",
                          gap: 8,
                        }}
                      >
                        <Text
                          style={{
                            width: 82,
                            fontSize: 10.5,
                            fontWeight: "600",
                            color: studioTokens().accent.primary,
                          }}
                        >
                          {p.name}
                        </Text>
                        <Text
                          style={{
                            flex: 1,
                            fontSize: 10.5,
                            color: studioTokens().text.secondary,
                          }}
                        >
                          {p.desc}
                        </Text>
                      </View>
                    ))}
                  </View>
                ) : null}

                {/* Example Snippet */}
                {card.doc.example ? (
                  <View
                    style={{
                      paddingTop: 5,
                      paddingBottom: 5,
                      paddingLeft: 8,
                      paddingRight: 8,
                      borderRadius: 6,
                      backgroundColor: studioTokens().surface.dim,
                    }}
                  >
                    <Text
                      style={{
                        fontSize: 10.5,
                        color: studioTokens().text.secondary,
                      }}
                    >
                      {card.doc.example}
                    </Text>
                  </View>
                ) : null}
              </View>
            ) : null}
          </View>
        );
      }}
    </View>
  );
}
