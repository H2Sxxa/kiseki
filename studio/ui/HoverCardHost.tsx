import { signal, Text, View } from "nsh";
import { Card, Divider } from "nsh-m3";
import type { RichHoverDoc } from "../store/studioStore";
import { studioTokens } from "./theme";

export interface RootHoverCardState {
  pageX: number;
  pageY: number;
  lineHeight: number;
  doc: RichHoverDoc | null;
  errors: string[];
}

const activeHoverCard = signal<RootHoverCardState | null>(null);

/** Shows or dismisses the root-level editor hover documentation card. */
export function setEditorHoverCard(state: RootHoverCardState | null) {
  activeHoverCard.set(state);
}

/** Root-level overlay host so editor hover cards float freely above narrow split panes. */
export function HoverCardHost() {
  const winWidth = signal(1280);
  const winHeight = signal(800);

  return (
    <View
      onLayout={({ bounds }) => {
        winWidth.set(bounds.size.width);
        winHeight.set(bounds.size.height);
      }}
      style={{
        position: "absolute",
        top: 0,
        left: 0,
        right: 0,
        bottom: 0,
        pointerEvents: "none",
      }}
    >
      {() => {
        const card = activeHoverCard();
        if (!card) return null;
        const ww = winWidth();
        const wh = winHeight();
        const lh = card.lineHeight;
        const cardWidth = Math.min(380, Math.max(240, ww - 24));
        const left = Math.max(
          12,
          Math.min(Math.round(card.pageX - 16), Math.max(12, ww - cardWidth - 12)),
        );
        const approxCharsPerLine = Math.max(28, Math.floor((cardWidth - 36) / 6.6));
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
          32 +
          (card.doc ? sigLines * 17 + 16 + summaryLines * 17 + 14 : 0) +
          (card.doc?.params.length ?? 0) * 24 +
          (exampleLines > 0 ? exampleLines * 16 + 20 : 0) +
          card.errors.length * 24;
        const spaceBelow = wh - (card.pageY + lh + 8);
        const spaceAbove = card.pageY - lh - 8;
        const placeAbove = spaceBelow < estHeight && spaceAbove > spaceBelow;
        const verticalPos = placeAbove
          ? { bottom: Math.max(12, Math.round(wh - card.pageY + 12)) }
          : {
              top: Math.max(
                12,
                Math.min(Math.round(card.pageY + 14), Math.max(12, wh - estHeight - 12)),
              ),
            };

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
                    style={{ fontSize: 11, lineHeight: 15 }}
                  >
                    {err}
                  </Text>
                ))}
              </View>
            ) : null}
            {card.doc ? (
              <View>
                {/* Header: Signature + M3 Tonal Category Badge */}
                <View
                  style={{
                    flexDirection: "row",
                    alignItems: "center",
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
                      fontWeight: "600",
                      lineHeight: 16,
                      fontFamily: "monospace",
                    }}
                  >
                    {card.doc.signature}
                  </Text>
                  <View
                    class="bg-m3-secondary-container"
                    style={{
                      paddingLeft: 7,
                      paddingRight: 7,
                      paddingTop: 2,
                      paddingBottom: 2,
                      borderRadius: 6,
                    }}
                  >
                    <Text
                      class="text-m3-on-secondary-container"
                      style={{
                        fontSize: 9.5,
                        fontWeight: "600",
                        lineHeight: 13,
                      }}
                    >
                      {card.doc.badge}
                    </Text>
                  </View>
                </View>

                <Divider />

                {/* Body: Summary + Formula Strip + Parameter Table */}
                <View
                  style={{
                    paddingLeft: 12,
                    paddingRight: 12,
                    paddingTop: 8,
                    paddingBottom: 9,
                    gap: 8,
                  }}
                >
                  {(() => {
                    const rawLines = card.doc.summary
                      .split("\n")
                      .map((l) => l.trim())
                      .filter((l) => l.length > 0);
                    const isFormula = (line: string, idx: number) =>
                      idx > 0 &&
                      (line.startsWith("pos(") ||
                        line.startsWith("p(") ||
                        line.startsWith("L_out") ||
                        line.startsWith("x ="));
                    const proseLines = rawLines.filter((l, i) => !isFormula(l, i));
                    const formulaLines = rawLines.filter((l, i) => isFormula(l, i));
                    return (
                      <View style={{ gap: 6 }}>
                        {proseLines.length > 0 ? (
                          <Text
                            class="text-m3-on-surface"
                            style={{ fontSize: 11.5, lineHeight: 17 }}
                          >
                            {proseLines.join(" ")}
                          </Text>
                        ) : null}
                        {formulaLines.length > 0 ? (
                          <View
                            class="bg-m3-surface-container-highest"
                            style={{
                              paddingLeft: 9,
                              paddingRight: 9,
                              paddingTop: 6,
                              paddingBottom: 6,
                              borderRadius: 6,
                              gap: 3,
                            }}
                          >
                            {formulaLines.map((fLine) => (
                              <Text
                                class="text-m3-tertiary"
                                style={{
                                  fontSize: 11,
                                  fontWeight: "600",
                                  lineHeight: 16,
                                  fontFamily: "monospace",
                                }}
                              >
                                {fLine}
                              </Text>
                            ))}
                          </View>
                        ) : null}
                      </View>
                    );
                  })()}

                  {card.doc.params.length > 0 ? (
                    <View style={{ gap: 5 }}>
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
                              width: 72,
                              fontSize: 10.5,
                              fontWeight: "600",
                              lineHeight: 15,
                              fontFamily: "monospace",
                            }}
                          >
                            {p.name}
                          </Text>
                          <Text
                            class="text-m3-on-surface-variant"
                            style={{
                              flex: 1,
                              fontSize: 10.5,
                              lineHeight: 15,
                            }}
                          >
                            {p.desc}
                          </Text>
                        </View>
                      ))}
                    </View>
                  ) : null}
                </View>

                {/* Footer Example Snippet */}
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
