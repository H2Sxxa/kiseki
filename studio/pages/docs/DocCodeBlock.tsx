import { cleanup, Clipboard, colorScheme, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button, Card, Icon } from "nsh-m3";
import { CHECK, CONTENT_COPY, PLAY_ARROW } from "nsh-m3/icons/outlined";
import {
  highlightCodeSnippet,
  openDocRecipeInStudio,
  type SemanticTokenSpan,
} from "../../store/studioStore";
import { studioTokens } from "../../ui";

interface LineSegment {
  text: string;
  token: SemanticTokenSpan["token"] | null;
}

function tokenColor(token: SemanticTokenSpan["token"] | null): string {
  const isLight = colorScheme() === "light";
  switch (token) {
    case "comment":
      return isLight ? "#64748b" : "#6b7280";
    case "keyword":
      return isLight ? "#7c3aed" : "#c4b5fd";
    case "string":
      return isLight ? "#15803d" : "#86efac";
    case "number":
      return isLight ? "#b45309" : "#fcd34d";
    case "title":
      return isLight ? "#0369a1" : "#7dd3fc";
    case "attr":
      return isLight ? "#0f766e" : "#5eead4";
    case "built":
      return isLight ? "#be185d" : "#f9a8d4";
    default:
      return studioTokens().text.primary;
  }
}

function buildHighlightedLines(code: string, lang: string): LineSegment[][] {
  const lines = code.split("\n");
  const normalizedLang = lang.toLowerCase();
  const spans =
    normalizedLang === "dmk" ||
    normalizedLang === "world" ||
    normalizedLang === "wgsl"
      ? highlightCodeSnippet(code, normalizedLang)
      : [];

  if (spans.length === 0) {
    return lines.map((line) => [{ text: line.length > 0 ? line : " ", token: null }]);
  }

  const byLine = new Map<number, SemanticTokenSpan[]>();
  for (const span of spans) {
    const bucket = byLine.get(span.line);
    if (bucket) {
      bucket.push(span);
    } else {
      byLine.set(span.line, [span]);
    }
  }

  return lines.map((line, lineIdx) => {
    const lineSpans = byLine.get(lineIdx);
    if (!lineSpans || lineSpans.length === 0) {
      return [{ text: line.length > 0 ? line : " ", token: null }];
    }
    lineSpans.sort((a, b) => a.startCol - b.startCol);
    const segments: LineSegment[] = [];
    let cursor = 0;
    for (const span of lineSpans) {
      const start = Math.max(cursor, Math.min(span.startCol, line.length));
      const end = Math.max(start, Math.min(span.endCol, line.length));
      if (start > cursor) {
        segments.push({ text: line.slice(cursor, start), token: null });
      }
      if (end > start) {
        segments.push({ text: line.slice(start, end), token: span.token });
      }
      cursor = end;
    }
    if (cursor < line.length) {
      segments.push({ text: line.slice(cursor), token: null });
    }
    return segments.length > 0 ? segments : [{ text: " ", token: null }];
  });
}

function isRunnableRecipe(code: string, lang: string): "dmk" | "world" | null {
  const lower = lang.toLowerCase();
  if (lower === "dmk" && /\bspell\s+[A-Za-z_]\w*\s*\{/.test(code)) {
    return "dmk";
  }
  if (
    lower === "world" &&
    code.split("\n").length >= 4 &&
    /(?:spawn_origin:|solid\s+\w+|entity\s+\w+|voxel_box\s+)/.test(code)
  ) {
    return "world";
  }
  return null;
}

/** Syntax-highlighted documentation code block with Copy and optional Try-in-Studio actions. */
export function DocCodeBlock(props: { code: string; lang: string }) {
  const copyState = signal<"idle" | "copied" | "failed">("idle");
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  cleanup(() => {
    if (copyTimer !== null) clearTimeout(copyTimer);
  });

  const highlightedLines = buildHighlightedLines(props.code, props.lang);
  const runnableLang = isRunnableRecipe(props.code, props.lang);
  const badge = props.lang ? props.lang.toUpperCase() : "TEXT";

  const onCopy = () => {
    if (copyTimer !== null) clearTimeout(copyTimer);
    Clipboard.writeText(props.code)
      .then((res) => {
        copyState.set(res === "failed" ? "failed" : "copied");
      })
      .catch(() => {
        copyState.set("failed");
      })
      .finally(() => {
        copyTimer = setTimeout(() => {
          copyTimer = null;
          copyState.set("idle");
        }, 1800);
      });
  };

  return (
    <Card
      variant="filled"
      containerColor="surfaceContainer"
      shape="medium"
      elevation={0}
      style={{ overflow: "hidden" }}
    >
      <View
        class="bg-m3-surface-container-high"
        style={{
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          paddingLeft: 12,
          paddingRight: 8,
          height: 34,
          gap: 8,
        }}
      >
        <Text
          class="text-m3-on-surface-variant"
          style={{ fontSize: 11, fontFamily: "monospace", fontWeight: "600" }}
        >
          {badge}
        </Text>
        <View style={{ flexDirection: "row", alignItems: "center", gap: 4 }}>
          {runnableLang ? (
            <Button
              leadingIcon={<Icon source={PLAY_ARROW} size={15} />}
              label={t("docs.tryInStudio")}
              variant="tonal"
              size={24}
              onPress={() => openDocRecipeInStudio(runnableLang, props.code)}
            />
          ) : null}
          <Button
            leadingIcon={
              <Icon
                source={copyState() === "copied" ? CHECK : CONTENT_COPY}
                size={15}
              />
            }
            label={
              copyState() === "copied"
                ? t("docs.copied")
                : copyState() === "failed"
                  ? t("docs.copyFailed")
                  : t("docs.copy")
            }
            variant={copyState() === "copied" ? "tonal" : "text"}
            size={24}
            onPress={onCopy}
          />
        </View>
      </View>

      <View style={{ padding: 12, gap: 1 }}>
        {() =>
          highlightedLines.map((segments) => (
            <Text
              style={{
                fontSize: 12,
                lineHeight: 19,
                fontFamily: "monospace",
                color: studioTokens().text.primary,
              }}
            >
              {segments.map((seg) => (
                <Text
                  style={{
                    fontSize: 12,
                    lineHeight: 19,
                    fontFamily: "monospace",
                    color: tokenColor(seg.token),
                  }}
                >
                  {seg.text}
                </Text>
              ))}
            </Text>
          ))
        }
      </View>
    </Card>
  );
}
