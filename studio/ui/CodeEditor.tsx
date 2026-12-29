import { keymap, signal, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Editor } from "nsh/base";
import type {
  EditorBlock,
  EditorCompletionItem,
  EditorCompletionRequest,
  EditorDecoration,
  EditorDiagnostic,
  EditorRef,
  EditorSearchResult,
} from "nsh/base";
import { Card, Divider, Icon } from "nsh-m3";
import { ERROR } from "nsh-m3/icons/outlined";
import type { LspDefinitionTarget, RichHoverDoc } from "../store/studioStore";
import { FindReplaceBar } from "./FindReplaceBar";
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
  getDefinition?: (line: number, column: number) => LspDefinitionTarget | null;
  activeFileIndex?: number;
  onNavigateDefinition?: (target: LspDefinitionTarget) => void;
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
  const scrollX = signal(0);
  const scrollY = signal(0);
  const editorWidth = signal(420);
  const editorHeight = signal(480);
  const hoverCard = signal<HoverCardState | null>(null);
  const findOpen = signal(false);
  const replaceOpen = signal(false);
  const findQuery = signal("");
  const replaceText = signal("");
  const findCase = signal(false);
  const findWholeWord = signal(false);
  const findRegex = signal(false);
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
        editorWidth.set(bounds.size.width);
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
          if (dx * dx + dy * dy > 24 * 24) {
            dismissHover();
          }
        }
      }}
      onMouseLeave={dismissHover}
      onMouseUp={dismissHover}
      style={{
        flex: 1,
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
            ? {
                query: findQuery(),
                caseSensitive: findCase(),
                wholeWord: findWholeWord(),
                regex: findRegex(),
              }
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
        completionTriggerCharacters={[":", "(", "@", "{", ",", "=", "."]}
        onDefinitionRequest={(req) => {
          if (!props.getDefinition || !editorRef) return;
          const target = props.getDefinition(
            req.position.line,
            req.position.column,
          );
          if (!target) {
            if (req.trigger === "hover") {
              editorRef.hideDefinitionLink();
            }
            return;
          }
          if (req.trigger === "hover") {
            editorRef.presentDefinitionLink(req.id, req.range);
            return;
          }
          dismissHover();
          editorRef.hideDefinitionLink();
          if (
            props.activeFileIndex !== undefined &&
            target.fileIndex !== props.activeFileIndex &&
            props.onNavigateDefinition
          ) {
            props.onNavigateDefinition(target);
            setTimeout(() => {
              editorRef?.goToLine(target.line);
              editorRef?.focus();
            }, 30);
          } else {
            editorRef.goToLine(target.line);
            editorRef.focus();
          }
        }}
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
          const movedY = Math.abs(offset.y - scrollY()) > 1;
          const movedX = Math.abs(offset.x - scrollX()) > 1;
          if (movedY || movedX) {
            if (movedY) scrollY.set(offset.y);
            if (movedX) scrollX.set(offset.x);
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
        return (
          <FindReplaceBar
            query={findQuery}
            onQueryChange={(v) => findQuery.set(v)}
            replaceText={replaceText}
            onReplaceTextChange={(v) => replaceText.set(v)}
            replaceOpen={replaceOpen}
            onToggleReplace={() => replaceOpen.set(!replaceOpen())}
            caseSensitive={findCase}
            onToggleCaseSensitive={() => findCase.set(!findCase())}
            wholeWord={findWholeWord}
            onToggleWholeWord={() => findWholeWord.set(!findWholeWord())}
            regex={findRegex}
            onToggleRegex={() => findRegex.set(!findRegex())}
            searchResult={searchResult}
            onFindNext={() => editorRef?.run("findNext")}
            onFindPrevious={() => editorRef?.run("findPrevious")}
            onReplace={() => editorRef?.replace(replaceText())}
            onReplaceAll={() => {
              void editorRef?.replaceAll(replaceText());
            }}
            onClose={closeFind}
          />
        );
      }}

      {/* VS Code-style Structured Hover Documentation & Diagnostic Card */}
      {() => {
        const card = hoverCard();
        if (!card) return null;
        const lh = lineHeight();
        const sx = scrollX();
        const sy = scrollY();
        const ew = editorWidth();
        const eh = editorHeight();
        const rowY = card.line * lh - sy;
        const gutterW = (props.lineNumbers ?? true) ? 50 : 14;
        const cardWidth = Math.min(360, Math.max(220, ew - 24));
        const rawLeft = Math.round(gutterW + card.col * fontSize() * 0.6 - sx);
        const left = Math.max(
          10,
          Math.min(rawLeft, Math.max(10, ew - cardWidth - 12)),
        );
        const approxCharsPerLine = Math.max(24, Math.floor((cardWidth - 36) / 6.6));
        const sigLines = card.doc
          ? Math.max(1, Math.ceil(card.doc.signature.length / (approxCharsPerLine - 10)))
          : 0;
        const summaryLines = card.doc
          ? Math.max(1, Math.ceil(card.doc.summary.length / approxCharsPerLine))
          : 0;
        const exampleLines = card.doc?.example
          ? card.doc.example
              .split("\n")
              .reduce(
                (acc, l) => acc + Math.max(1, Math.ceil(l.length / approxCharsPerLine)),
                0,
              )
          : 0;
        const estHeight =
          28 +
          (card.doc ? sigLines * 17 + 16 + summaryLines * 17 + 14 : 0) +
          (card.doc?.params.length ?? 0) * 24 +
          (exampleLines > 0 ? exampleLines * 16 + 20 : 0) +
          card.errors.length * 24;
        const spaceBelow = eh - (rowY + lh + 6);
        const spaceAbove = rowY - 6;
        const placeAbove = spaceBelow < estHeight && spaceAbove > spaceBelow;
        const verticalPos = placeAbove
          ? { bottom: Math.max(8, eh - rowY + 6) }
          : { top: Math.max(8, Math.min(rowY + lh + 6, Math.max(8, eh - estHeight - 8))) };

        return (
          <Card
            variant="elevated"
            containerColor="surfaceContainerHigh"
            shape="medium"
            elevation={3}
            style={{
              position: "absolute",
              ...verticalPos,
              left,
              width: cardWidth,
              overflow: "hidden",
              pointerEvents: "none",
            }}
          >
            {card.errors.length > 0 ? (
              <View
                class="bg-m3-error-container"
                style={{
                  paddingLeft: 10,
                  paddingRight: 10,
                  paddingTop: 7,
                  paddingBottom: 7,
                  gap: 3,
                }}
              >
                {card.errors.map((err) => (
                  <Text
                    class="text-m3-on-error-container"
                    style={{
                      fontSize: 11,
                      lineHeight: 15,
                    }}
                  >
                    {err}
                  </Text>
                ))}
              </View>
            ) : null}

            {card.doc ? (
              <View>
                {/* Header: Signature + Pill Badge */}
                <View
                  style={{
                    flexDirection: "row",
                    alignItems: "flex-start",
                    justifyContent: "space-between",
                    gap: 8,
                    paddingLeft: 12,
                    paddingRight: 10,
                    paddingTop: 9,
                    paddingBottom: 8,
                  }}
                >
                  <Text
                    class="text-m3-primary"
                    style={{
                      flex: 1,
                      fontSize: 11.5,
                      lineHeight: 16,
                      fontFamily: "monospace",
                      fontWeight: "600",
                    }}
                  >
                    {card.doc.signature}
                  </Text>
                  <View
                    class="bg-m3-secondary-container"
                    style={{
                      paddingLeft: 7,
                      paddingRight: 7,
                      paddingTop: 1.5,
                      paddingBottom: 1.5,
                      borderRadius: 999,
                      flexShrink: 0,
                    }}
                  >
                    <Text
                      class="text-m3-on-secondary-container"
                      style={{
                        fontSize: 9.5,
                        fontWeight: "600",
                      }}
                    >
                      {card.doc.badge}
                    </Text>
                  </View>
                </View>

                <Divider />

                {/* Body: Summary + Compact Parameter Table */}
                <View
                  style={{
                    paddingLeft: 12,
                    paddingRight: 12,
                    paddingTop: 8,
                    paddingBottom: card.doc.example ? 8 : 10,
                    gap: 7,
                  }}
                >
                  {(() => {
                    const [desc, ...formulaLines] = card.doc.summary.split("\n");
                    const formula = formulaLines.join("\n").trim();
                    return (
                      <View style={{ gap: 5 }}>
                        <Text
                          class="text-m3-on-surface"
                          style={{
                            fontSize: 11.5,
                            lineHeight: 16.5,
                          }}
                        >
                          {desc}
                        </Text>
                        {formula ? (
                          <View
                            class="bg-m3-surface-container-highest"
                            style={{
                              paddingLeft: 8,
                              paddingRight: 8,
                              paddingTop: 4,
                              paddingBottom: 4,
                              borderRadius: 6,
                              alignSelf: "flex-start",
                            }}
                          >
                            <Text
                              class="text-m3-tertiary"
                              style={{
                                fontSize: 11,
                                lineHeight: 16,
                                fontFamily: "monospace",
                                fontWeight: "600",
                              }}
                            >
                              {formula}
                            </Text>
                          </View>
                        ) : null}
                      </View>
                    );
                  })()}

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
                            class="text-m3-primary"
                            style={{
                              minWidth: 58,
                              maxWidth: 96,
                              fontSize: 10.5,
                              lineHeight: 15.5,
                              fontFamily: "monospace",
                              fontWeight: "600",
                            }}
                          >
                            {p.name}
                          </Text>
                          <Text
                            class="text-m3-on-surface-variant"
                            style={{
                              flex: 1,
                              fontSize: 10.5,
                              lineHeight: 15.5,
                            }}
                          >
                            {p.desc}
                          </Text>
                        </View>
                      ))}
                    </View>
                  ) : null}
                </View>

                {/* Footer Example Snippet (subtle tinted strip with left accent bar) */}
                {card.doc.example ? (
                  <>
                    <Divider />
                    <View
                      class="bg-m3-surface-container"
                      style={{
                        paddingLeft: 10,
                        paddingRight: 12,
                        paddingTop: 6,
                        paddingBottom: 7,
                        borderLeftWidth: 2,
                        borderLeftColor: studioTokens().accent.primary,
                      }}
                    >
                      <Text
                        class="text-m3-on-surface-variant"
                        style={{
                          fontSize: 10.5,
                          lineHeight: 15,
                          fontFamily: "monospace",
                        }}
                      >
                        {card.doc.example}
                      </Text>
                    </View>
                  </>
                ) : null}
              </View>
            ) : null}
          </Card>
        );
      }}
    </View>
  );
}
