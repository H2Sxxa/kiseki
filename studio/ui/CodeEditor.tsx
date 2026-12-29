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
import { Icon } from "nsh-m3";
import { ERROR } from "nsh-m3/icons/outlined";
import type { LspDefinitionTarget, RichHoverDoc } from "../store/studioStore";
import { FindReplaceBar } from "./FindReplaceBar";
import { setEditorHoverCard } from "./HoverCardHost";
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

/** Styled `.dmk` / `.world` code editor wrapping `nsh/base` `Editor` with semantic tokens, completion, hover docs & same-line Error Lens. */
export function CodeEditor(props: CodeEditorProps) {
  const fontSize = () => props.fontSize ?? 12;
  const lineHeight = () => Math.round(fontSize() * 1.58);
  const scrollX = signal(0);
  const scrollY = signal(0);
  const editorHeight = signal(480);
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
    setEditorHoverCard(null);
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
          setEditorHoverCard({
            pageX: e.pagePosition.x,
            pageY: e.pagePosition.y,
            lineHeight: lineHeight(),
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
    </View>
  );
}
