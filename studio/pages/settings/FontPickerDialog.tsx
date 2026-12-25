import { Scroll, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Fonts } from "nsh-fonts";
import {
  Button,
  Dialog,
  Icon,
  List,
  ListItem,
  M3,
  SearchBar,
} from "nsh-m3";
import { AUTO_AWESOME, CHECK, DESKTOP_WINDOWS } from "nsh-m3/icons/outlined";
import {
  setUiFallbackFontPreference,
  setUiFontPreference,
  UI_FONT_GOOGLE_SANS_FLEX,
  UI_FONT_SYSTEM,
  uiFallbackFontPreference,
  uiFontPreference,
} from "../../store/studioStore";
import { BUNDLED_GOOGLE_SANS_FLEX_FAMILY } from "../../ui/typography";

export type FontPickerMode = "primary" | "fallback";

const MAX_UNFILTERED_SYSTEM_FONTS = 80;

let cachedSystemFonts: string[] | null = null;

function getSystemFonts(): string[] {
  if (cachedSystemFonts !== null) return cachedSystemFonts;
  cachedSystemFonts = Fonts.available() ? Fonts.families() : [];
  return cachedSystemFonts;
}

function FontPreviewTrailing(props: {
  sample: string;
  previewFamily?: string;
  selected: boolean;
}) {
  return (
    <View
      style={{
        flexDirection: "row",
        alignItems: "center",
        gap: 10,
        flexShrink: 0,
      }}
    >
      <Text
        class={
          props.selected
            ? "text-m3-on-secondary-container"
            : "text-m3-on-surface-variant"
        }
        style={{
          fontSize: 13,
          opacity: 0.78,
          ...(props.previewFamily ? { fontFamily: props.previewFamily } : {}),
        }}
      >
        {props.sample}
      </Text>
      {props.selected ? (
        <Icon source={CHECK} size={18} color="onSecondaryContainer" />
      ) : null}
    </View>
  );
}

/** Searchable Material 3 dialog for picking primary or fallback (CJK) UI fonts. */
export function FontPickerDialog(props: {
  open: () => boolean;
  mode: () => FontPickerMode;
  onDismiss: () => void;
}) {
  const query = signal("");

  function selectFont(value: string) {
    if (props.mode() === "fallback") {
      setUiFallbackFontPreference(value);
    } else {
      setUiFontPreference(value);
    }
    props.onDismiss();
  }

  return (
    <Dialog
      open={props.open()}
      title={
        props.mode() === "fallback"
          ? t("settings.general.fallbackFontPickerTitle")
          : t("settings.general.fontPickerTitle")
      }
      onDismiss={props.onDismiss}
      actions={
        <Button
          variant="text"
          label={t("settings.general.fontPickerClose")}
          onPress={props.onDismiss}
        />
      }
    >
      <View style={{ width: "100%", gap: 12 }}>
        {/* Kept outside reactive list closures so typing never remounts or blurs the input. */}
        <SearchBar
          size="compact"
          class="bg-m3-surface-container-highest"
          style={{ width: "100%" }}
          value={query()}
          placeholder={t("settings.general.fontSearchPlaceholder")}
          onChange={({ value }) => query.set(value)}
        />

        <View
          class="bg-m3-surface-container-lowest"
          style={{
            width: "100%",
            borderRadius: 18,
            padding: 8,
            overflow: "hidden",
          }}
        >
          <Scroll
            style={{ height: 340, width: "100%" }}
            contentStyle={{ gap: 12 }}
          >
            {() => {
              const isOpen = props.open();
              // Defer system font enumeration until first open, while keeping content mounted
              // during Dialog's closing spring animation.
              if (!isOpen && cachedSystemFonts === null) return null;

              const mode = props.mode();
              const isFallback = mode === "fallback";
              const sample = isFallback ? "中文 Aa 123" : "AaBb 123";
              const current = isFallback
                ? uiFallbackFontPreference()
                : uiFontPreference();
              const rawQuery = query().trim();
              const lowerQuery = rawQuery.toLowerCase();
              const allSystemFonts = getSystemFonts();
              const filteredSystemFonts = lowerQuery
                ? allSystemFonts.filter((name) =>
                    name.toLowerCase().includes(lowerQuery),
                  )
                : allSystemFonts.slice(0, MAX_UNFILTERED_SYSTEM_FONTS);
              const hiddenCount =
                !lowerQuery &&
                allSystemFonts.length > MAX_UNFILTERED_SYSTEM_FONTS
                  ? allSystemFonts.length - MAX_UNFILTERED_SYSTEM_FONTS
                  : 0;

              const googleLabel = t("settings.general.fontGoogleFlex");
              const systemLabel = t("settings.general.fontSystem");
              const showGoogle =
                !isFallback &&
                (!lowerQuery ||
                  googleLabel.toLowerCase().includes(lowerQuery) ||
                  "google sans flex".includes(lowerQuery));
              const showSystem =
                !lowerQuery ||
                systemLabel.toLowerCase().includes(lowerQuery) ||
                "system".includes(lowerQuery);

              return (
                <>
                  {showGoogle || showSystem ? (
                    <List variant="segmented">
                      {showGoogle ? (
                        <ListItem
                          headline={googleLabel}
                          supportingText={t("settings.general.fontGoogleFlexDesc")}
                          leading={
                            <Icon
                              source={AUTO_AWESOME}
                              size={20}
                              color={
                                current === UI_FONT_GOOGLE_SANS_FLEX
                                  ? "onSecondaryContainer"
                                  : "onSurfaceVariant"
                              }
                            />
                          }
                          trailing={
                            <FontPreviewTrailing
                              sample={sample}
                              previewFamily={BUNDLED_GOOGLE_SANS_FLEX_FAMILY}
                              selected={current === UI_FONT_GOOGLE_SANS_FLEX}
                            />
                          }
                          selected={current === UI_FONT_GOOGLE_SANS_FLEX}
                          onPress={() => selectFont(UI_FONT_GOOGLE_SANS_FLEX)}
                        />
                      ) : null}

                      {showSystem ? (
                        <ListItem
                          headline={systemLabel}
                          supportingText={
                            isFallback
                              ? t("settings.general.fallbackFontSystemDesc")
                              : t("settings.general.fontSystemDesc")
                          }
                          leading={
                            <Icon
                              source={DESKTOP_WINDOWS}
                              size={20}
                              color={
                                current === UI_FONT_SYSTEM
                                  ? "onSecondaryContainer"
                                  : "onSurfaceVariant"
                              }
                            />
                          }
                          trailing={
                            <FontPreviewTrailing
                              sample={sample}
                              selected={current === UI_FONT_SYSTEM}
                            />
                          }
                          selected={current === UI_FONT_SYSTEM}
                          onPress={() => selectFont(UI_FONT_SYSTEM)}
                        />
                      ) : null}
                    </List>
                  ) : null}

                  {filteredSystemFonts.length > 0 ? (
                    <View style={{ gap: 6 }}>
                      <Text
                        class="text-m3-on-surface-variant"
                        style={{
                          ...M3.typography("labelMedium"),
                          paddingHorizontal: 8,
                        }}
                      >
                        {t("settings.general.fontInstalledHeading", {
                          count: allSystemFonts.length,
                        })}
                      </Text>
                      <List variant="segmented">
                        {filteredSystemFonts.map((family) => (
                          <ListItem
                            headline={family}
                            trailing={
                              <FontPreviewTrailing
                                sample={sample}
                                previewFamily={family}
                                selected={current === family}
                              />
                            }
                            selected={current === family}
                            onPress={() => selectFont(family)}
                          />
                        ))}
                      </List>
                      {hiddenCount > 0 ? (
                        <Text
                          class="text-m3-on-surface-variant"
                          style={{
                            ...M3.typography("bodySmall"),
                            paddingHorizontal: 8,
                            paddingVertical: 4,
                          }}
                        >
                          {t("settings.general.fontSearchMoreHint", {
                            count: hiddenCount,
                          })}
                        </Text>
                      ) : null}
                    </View>
                  ) : !showGoogle && !showSystem ? (
                    <Text
                      class="text-m3-on-surface-variant"
                      style={{
                        ...M3.typography("bodySmall"),
                        paddingHorizontal: 8,
                        paddingVertical: 16,
                      }}
                    >
                      {t("settings.general.fontNoMatches", { query: rawQuery })}
                    </Text>
                  ) : null}
                </>
              );
            }}
          </Scroll>
        </View>
      </View>
    </Dialog>
  );
}
