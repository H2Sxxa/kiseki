import { View } from "nsh";
import type { JSX } from "nsh";
import { Editor } from "nsh/base";
import type {
  EditorBlock,
  EditorDecoration,
  EditorDiagnostic,
} from "nsh/base";
import { studioTokens } from "./theme";

export interface CodeEditorProps {
  value: string;
  decorations: EditorDecoration[];
  diagnostics: EditorDiagnostic[];
  blocks?: EditorBlock[];
  renderBlock?: (block: EditorBlock) => JSX.Element;
  onChange: (value: string) => void;
}

/** Styled `.dmk` code editor wrapping `nsh/base` `Editor` with reactive light/dark surface. */
export function CodeEditor(props: CodeEditorProps) {
  return (
    <View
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
        value={props.value}
        language="rust"
        fontSize={12}
        lineHeight={19}
        lineNumbers
        gutterDecorationsWidth={3}
        indentGuides={false}
        folding={false}
        decorations={props.decorations}
        diagnostics={props.diagnostics}
        blocks={props.blocks}
        renderBlock={props.renderBlock}
        onChange={({ value }) => props.onChange(value)}
        style={{ flex: 1 }}
      />
    </View>
  );
}
