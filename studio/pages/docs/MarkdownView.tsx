import { computed, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Card, Divider, M3 } from "nsh-m3";
import { studioTokens } from "../../ui";
import { DocCodeBlock } from "./DocCodeBlock";

type MdBlock =
  | { kind: "heading"; level: 1 | 2 | 3; text: string }
  | { kind: "paragraph"; text: string }
  | { kind: "blockquote"; lines: string[] }
  | { kind: "list"; ordered: boolean; items: { marker: string; text: string; indent: number }[] }
  | { kind: "code"; lang: string; code: string }
  | { kind: "table"; headers: string[]; rows: string[][] }
  | { kind: "rule" };

interface MdSection {
  heading: MdBlock | null;
  blocks: MdBlock[];
  searchText: string;
}

type InlinePart =
  | { kind: "text"; text: string }
  | { kind: "code"; text: string }
  | { kind: "bold"; text: string }
  | { kind: "italic"; text: string };

const INLINE_RE = /`([^`]+)`|\*\*([^*]+)\*\*|\*([^*]+)\*/g;

function parseInline(text: string): InlinePart[] {
  const parts: InlinePart[] = [];
  let last = 0;
  INLINE_RE.lastIndex = 0;
  let match = INLINE_RE.exec(text);
  while (match !== null) {
    if (match.index > last) {
      parts.push({ kind: "text", text: text.slice(last, match.index) });
    }
    if (match[1] !== undefined) {
      parts.push({ kind: "code", text: match[1] });
    } else if (match[2] !== undefined) {
      parts.push({ kind: "bold", text: match[2] });
    } else if (match[3] !== undefined) {
      parts.push({ kind: "italic", text: match[3] });
    }
    last = match.index + match[0].length;
    match = INLINE_RE.exec(text);
  }
  if (last < text.length) {
    parts.push({ kind: "text", text: text.slice(last) });
  }
  return parts;
}

function splitTableRow(line: string): string[] {
  const trimmed = line.trim().replace(/^\|/, "").replace(/\|$/, "");
  return trimmed.split("|").map((cell) => cell.trim());
}

function isTableSeparator(line: string): boolean {
  const trimmed = line.trim();
  return /^\|?[\s:-]+(?:\|[\s:-]+)+\|?$/.test(trimmed);
}

function parseMarkdownBlocks(markdown: string): MdBlock[] {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const blocks: MdBlock[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (trimmed.length === 0) {
      i += 1;
      continue;
    }

    // Fenced code block
    if (trimmed.startsWith("```")) {
      const lang = trimmed.slice(3).trim();
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      blocks.push({ kind: "code", lang, code: codeLines.join("\n") });
      continue;
    }

    // Horizontal rule
    if (/^---+$/.test(trimmed)) {
      blocks.push({ kind: "rule" });
      i += 1;
      continue;
    }

    // Blockquote (> ...)
    if (/^>\s?/.test(trimmed)) {
      const quoteLines: string[] = [];
      while (i < lines.length) {
        const curTrim = lines[i].trim();
        if (!/^>\s?/.test(curTrim)) break;
        quoteLines.push(curTrim.replace(/^>\s?/, ""));
        i += 1;
      }
      blocks.push({ kind: "blockquote", lines: quoteLines });
      continue;
    }

    // Heading
    const headingMatch = /^(#{1,3})\s+(.*)$/.exec(trimmed);
    if (headingMatch) {
      blocks.push({
        kind: "heading",
        level: headingMatch[1].length as 1 | 2 | 3,
        text: headingMatch[2].trim(),
      });
      i += 1;
      continue;
    }

    // Markdown table
    if (
      trimmed.includes("|") &&
      i + 1 < lines.length &&
      isTableSeparator(lines[i + 1])
    ) {
      const headers = splitTableRow(line);
      const rows: string[][] = [];
      i += 2;
      while (i < lines.length) {
        const rowLine = lines[i].trim();
        if (rowLine.length === 0 || !rowLine.includes("|")) break;
        rows.push(splitTableRow(rowLine));
        i += 1;
      }
      blocks.push({ kind: "table", headers, rows });
      continue;
    }

    // List (unordered or ordered)
    const listStart = /^(\s*)(?:([-*])|(\d+\.))\s+(.*)$/.exec(line);
    if (listStart) {
      const ordered = listStart[3] !== undefined;
      const items: { marker: string; text: string; indent: number }[] = [];
      while (i < lines.length) {
        const m = /^(\s*)(?:([-*])|(\d+\.))\s+(.*)$/.exec(lines[i]);
        if (!m) break;
        items.push({
          marker: m[3] ?? "•",
          text: m[4].trim(),
          indent: Math.floor(m[1].length / 2),
        });
        i += 1;
      }
      blocks.push({ kind: "list", ordered, items });
      continue;
    }

    // Paragraph (join consecutive plain lines)
    const paraLines: string[] = [];
    while (i < lines.length) {
      const cur = lines[i];
      const curTrim = cur.trim();
      if (
        curTrim.length === 0 ||
        curTrim.startsWith("```") ||
        /^#{1,3}\s+/.test(curTrim) ||
        /^---+$/.test(curTrim) ||
        /^>\s?/.test(curTrim) ||
        /^(\s*)(?:[-*]|\d+\.)\s+/.test(cur) ||
        (curTrim.includes("|") &&
          i + 1 < lines.length &&
          isTableSeparator(lines[i + 1]))
      ) {
        break;
      }
      paraLines.push(curTrim);
      i += 1;
    }
    if (paraLines.length > 0) {
      blocks.push({ kind: "paragraph", text: paraLines.join(" ") });
    }
  }

  return blocks;
}

function blockSearchText(block: MdBlock): string {
  switch (block.kind) {
    case "heading":
    case "paragraph":
      return block.text;
    case "blockquote":
      return block.lines.join(" ");
    case "code":
      return `${block.lang}\n${block.code}`;
    case "list":
      return block.items.map((it) => it.text).join(" ");
    case "table":
      return [
        block.headers.join(" "),
        ...block.rows.map((r) => r.join(" ")),
      ].join(" ");
    case "rule":
      return "";
  }
}

function groupIntoSections(blocks: MdBlock[]): MdSection[] {
  const sections: MdSection[] = [];
  let current: MdSection = { heading: null, blocks: [], searchText: "" };

  for (const block of blocks) {
    if (block.kind === "heading" && block.level <= 2) {
      if (current.heading || current.blocks.length > 0) {
        sections.push(current);
      }
      current = {
        heading: block,
        blocks: [],
        searchText: block.text.toLowerCase(),
      };
    } else {
      current.blocks.push(block);
      current.searchText += " " + blockSearchText(block).toLowerCase();
    }
  }
  if (current.heading || current.blocks.length > 0) {
    sections.push(current);
  }
  return sections;
}

function InlineText(props: { text: string; fontSize?: number; lineHeight?: number }) {
  const fontSize = props.fontSize ?? 13.5;
  const lineHeight = props.lineHeight ?? 21;
  const parts = parseInline(props.text);

  return (
    <Text
      class="text-m3-on-surface"
      style={{ fontSize, lineHeight }}
    >
      {parts.map((part) => {
        switch (part.kind) {
          case "code":
            return (
              <Text
                style={{
                  fontSize: fontSize - 1,
                  lineHeight,
                  fontFamily: "monospace",
                  color: studioTokens().accent.primary,
                }}
              >
                {part.text}
              </Text>
            );
          case "bold":
            return (
              <Text
                class="text-m3-on-surface"
                style={{ fontSize, lineHeight, fontWeight: "700" }}
              >
                {part.text}
              </Text>
            );
          case "italic":
            return (
              <Text
                class="text-m3-on-surface-variant"
                style={{ fontSize, lineHeight, fontStyle: "italic" }}
              >
                {part.text}
              </Text>
            );
          case "text":
          default:
            return part.text;
        }
      })}
    </Text>
  );
}

function renderBlock(block: MdBlock) {
  switch (block.kind) {
    case "heading": {
      if (block.level === 1) {
        return (
          <View style={{ gap: 8, paddingBottom: 4 }}>
            <Text
              class="text-m3-on-surface"
              style={{ ...M3.typography("headlineSmall"), fontWeight: "600" }}
            >
              {block.text}
            </Text>
            <Divider />
          </View>
        );
      }
      if (block.level === 2) {
        return (
          <View style={{ paddingTop: 6, gap: 6 }}>
            <Text
              class="text-m3-primary"
              style={{ ...M3.typography("titleMedium"), fontWeight: "600" }}
            >
              {block.text}
            </Text>
            <Divider />
          </View>
        );
      }
      return (
        <Text
          class="text-m3-on-surface"
          style={{
            ...M3.typography("titleSmall"),
            fontWeight: "600",
            paddingTop: 4,
          }}
        >
          {block.text}
        </Text>
      );
    }

    case "paragraph":
      return <InlineText text={block.text} />;

    case "blockquote":
      return (
        <Card
          variant="filled"
          containerColor="surfaceContainerLow"
          shape="small"
          elevation={0}
          style={{
            flexDirection: "row",
            overflow: "hidden",
          }}
        >
          <View
            class="bg-m3-primary"
            style={{ width: 3, flexShrink: 0 }}
          />
          <View style={{ flex: 1, minWidth: 0, paddingHorizontal: 14, paddingVertical: 10, gap: 4 }}>
            {block.lines.map((line) =>
              line.trim().length > 0 ? (
                <InlineText text={line} fontSize={13} lineHeight={20} />
              ) : (
                <View style={{ height: 6 }} />
              ),
            )}
          </View>
        </Card>
      );

    case "list":
      return (
        <View style={{ gap: 6, paddingLeft: 4 }}>
          {block.items.map((item) => (
            <View
              style={{
                flexDirection: "row",
                alignItems: "flex-start",
                gap: 8,
                paddingLeft: item.indent * 16,
              }}
            >
              <Text
                class="text-m3-primary"
                style={{
                  fontSize: 13,
                  lineHeight: 21,
                  fontWeight: "600",
                  minWidth: block.ordered ? 20 : 12,
                }}
              >
                {item.marker}
              </Text>
              <View style={{ flex: 1, minWidth: 0 }}>
                <InlineText text={item.text} />
              </View>
            </View>
          ))}
        </View>
      );

    case "code":
      return <DocCodeBlock code={block.code} lang={block.lang} />;

    case "table":
      return (
        <Card
          variant="outlined"
          containerColor="surfaceContainerLowest"
          shape="medium"
          elevation={0}
          style={{ overflow: "hidden" }}
        >
          {/* Header row */}
          <View
            class="bg-m3-surface-container-high"
            style={{
              flexDirection: "row",
              paddingHorizontal: 12,
              paddingVertical: 8,
              gap: 12,
            }}
          >
            {block.headers.map((header) => (
              <View style={{ flex: 1, minWidth: 0 }}>
                <Text
                  class="text-m3-on-surface"
                  style={{ fontSize: 12, fontWeight: "600", lineHeight: 18 }}
                >
                  {header}
                </Text>
              </View>
            ))}
          </View>

          {/* Body rows */}
          {block.rows.map((row) => (
            <>
              <Divider />
              <View
                style={{
                  flexDirection: "row",
                  paddingHorizontal: 12,
                  paddingVertical: 8,
                  gap: 12,
                }}
              >
                {block.headers.map((_, colIdx) => (
                  <View style={{ flex: 1, minWidth: 0 }}>
                    <InlineText
                      text={row[colIdx] ?? ""}
                      fontSize={12.5}
                      lineHeight={19}
                    />
                  </View>
                ))}
              </View>
            </>
          ))}
        </Card>
      );

    case "rule":
      return <Divider />;
  }
}

/** Lightweight Material 3 Markdown renderer with section-level keyword filtering. */
export function MarkdownView(props: { markdown: string; query: string }) {
  const sections = computed(() =>
    groupIntoSections(parseMarkdownBlocks(props.markdown)),
  );
  const visible = computed(() => {
    const needle = props.query.trim().toLowerCase();
    const list = sections();
    if (needle.length === 0) return list;
    return list.filter((sec) => sec.searchText.includes(needle));
  });

  return (
    <View style={{ gap: 22 }}>
      {() => {
        const list = visible();
        if (list.length === 0) {
          return (
            <Card
              variant="filled"
              containerColor="surfaceContainerLow"
              shape="medium"
              elevation={0}
              style={{ padding: 20, alignItems: "center" }}
            >
              <Text
                class="text-m3-on-surface-variant"
                style={{ ...M3.typography("bodyMedium") }}
              >
                {t("docs.noMatches", { query: props.query.trim() })}
              </Text>
            </Card>
          );
        }
        return list.map((sec) => (
          <View style={{ gap: 12 }}>
            {sec.heading ? renderBlock(sec.heading) : null}
            {sec.blocks.map((block) => renderBlock(block))}
          </View>
        ));
      }}
    </View>
  );
}
