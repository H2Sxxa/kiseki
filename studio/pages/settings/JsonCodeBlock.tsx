import { colorScheme, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button, Card, Icon } from "nsh-m3";
import { CHECK, CONTENT_COPY } from "nsh-m3/icons/outlined";
import { studioTokens } from "../../ui";

type JsonTokenKind = "key" | "string" | "number" | "literal" | "punct" | "plain";

interface JsonToken {
  kind: JsonTokenKind;
  text: string;
}

const JSON_TOKEN_RE =
  /"(?:\\.|[^"\\])*"(?=\s*:)|"(?:\\.|[^"\\])*"|\b(?:true|false|null)\b|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?|[{}[\]:,]/g;

function tokenizeJsonLine(line: string): JsonToken[] {
  const tokens: JsonToken[] = [];
  let lastIndex = 0;
  JSON_TOKEN_RE.lastIndex = 0;
  let match = JSON_TOKEN_RE.exec(line);
  while (match !== null) {
    if (match.index > lastIndex) {
      tokens.push({ kind: "plain", text: line.slice(lastIndex, match.index) });
    }
    const text = match[0];
    let kind: JsonTokenKind = "plain";
    if (text.startsWith('"')) {
      const rest = line.slice(match.index + text.length).trimStart();
      kind = rest.startsWith(":") ? "key" : "string";
    } else if (text === "true" || text === "false" || text === "null") {
      kind = "literal";
    } else if (/^[{}[\]:,]$/.test(text)) {
      kind = "punct";
    } else {
      kind = "number";
    }
    tokens.push({ kind, text });
    lastIndex = match.index + text.length;
    match = JSON_TOKEN_RE.exec(line);
  }
  if (lastIndex < line.length) {
    tokens.push({ kind: "plain", text: line.slice(lastIndex) });
  }
  return tokens.length > 0 ? tokens : [{ kind: "plain", text: " " }];
}

function jsonTokenColor(kind: JsonTokenKind): string {
  const isLight = colorScheme() === "light";
  switch (kind) {
    case "key":
      return isLight ? "#0369a1" : "#7dd3fc";
    case "string":
      return isLight ? "#15803d" : "#86efac";
    case "number":
      return isLight ? "#b45309" : "#fcd34d";
    case "literal":
      return isLight ? "#7c3aed" : "#c4b5fd";
    case "punct":
      return isLight ? "#64748b" : "#94a3b8";
    case "plain":
    default:
      return studioTokens().text.secondary;
  }
}

/** Syntax-highlighted JSON snippet box with header badge and copy button. */
export function JsonCodeBlock(props: {
  code: string;
  badge: string;
  onCopy: () => void;
  copyState: "idle" | "copied" | "failed";
}) {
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
        }}
      >
        <Text
          class="text-m3-on-surface-variant"
          style={{ fontSize: 11, fontFamily: "monospace" }}
        >
          {props.badge}
        </Text>
        <Button
          leadingIcon={
            <Icon
              source={props.copyState === "copied" ? CHECK : CONTENT_COPY}
              size={15}
            />
          }
          label={
            props.copyState === "copied"
              ? t("settings.mcp.copied")
              : props.copyState === "failed"
                ? t("settings.mcp.copyFailed")
                : t("settings.mcp.copy")
          }
          variant={props.copyState === "copied" ? "tonal" : "text"}
          size={24}
          onPress={props.onCopy}
        />
      </View>

      <View style={{ padding: 12, gap: 2 }}>
        {() =>
          props.code.split("\n").map((line) => (
            <Text
              style={{
                fontSize: 12,
                lineHeight: 19,
                fontFamily: "monospace",
                color: studioTokens().text.secondary,
              }}
            >
              {tokenizeJsonLine(line).map((tok) => (
                <Text
                  style={{
                    fontSize: 12,
                    lineHeight: 19,
                    fontFamily: "monospace",
                    color: jsonTokenColor(tok.kind),
                  }}
                >
                  {tok.text}
                </Text>
              ))}
            </Text>
          ))
        }
      </View>
    </Card>
  );
}
