import { Scroll, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import { Globe, History, Play } from "nsh-icon-lucide";
import {
  jumpToTime,
  navigateTo,
  openActiveWorldFile,
  studioSnap,
} from "../store/studioStore";
import { iconClass, studioTokens, StudioButton, Surface } from "../ui";

/** Dedicated chronological `ReplayLog` & `HostEvent` inspection page compiled from the active `.world` script. */
export function ReplayPage() {
  return (
    <Surface
      variant="panel"
      style={{ flex: 1, padding: 20, gap: 14, overflow: "hidden" }}
    >
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
        }}
      >
        <View style={{ flexDirection: "row", alignItems: "center", gap: 8 }}>
          <Icon
            icon={History}
            size={18}
            strokeWidth={1.8}
            class={iconClass("primary")}
          />
          <Text
            style={{
              fontSize: 16,
              fontWeight: "600",
              color: studioTokens().text.primary,
            }}
          >
            {() => t("replay.title")}
          </Text>
        </View>

        <StudioButton
          icon={Globe}
          label={t("replay.editWorld")}
          variant="tonal"
          onPress={openActiveWorldFile}
        />
      </View>

      <Text style={{ fontSize: 12, color: studioTokens().text.secondary }}>
        {() =>
          t("replay.subtitle", {
            file: studioSnap().files[studioSnap().activeDmk]?.name ?? "none",
            world: studioSnap().worldName || "none",
            count: studioSnap().replayMarkers.length,
          })
        }
      </Text>

      <Scroll style={{ flex: 1 }}>
        <View style={{ gap: 6 }}>
          {() => {
            const markers = studioSnap().replayMarkers;
            if (markers.length === 0) {
              return (
                <Surface variant="inset" style={{ padding: 16 }}>
                  <Text
                    style={{ fontSize: 12, color: studioTokens().text.muted }}
                  >
                    {() => t("replay.empty")}
                  </Text>
                </Surface>
              );
            }
            return markers.map((ev, idx) => (
              <Surface
                variant="inset"
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  justifyContent: "space-between",
                  paddingTop: 10,
                  paddingBottom: 10,
                  paddingLeft: 14,
                  paddingRight: 14,
                }}
              >
                <View style={{ gap: 2 }}>
                  <Text
                    style={{
                      fontSize: 12.5,
                      fontWeight: "600",
                      color: studioTokens().text.primary,
                    }}
                  >
                    {`#${idx + 1} · ${ev.kind}`}
                  </Text>
                  <Text
                    style={{
                      fontSize: 11,
                      color: studioTokens().text.secondary,
                    }}
                  >
                    {t("replay.timestamp", { t: ev.t.toFixed(3) })}
                  </Text>
                </View>

                <StudioButton
                  icon={Play}
                  label={t("replay.inspect")}
                  variant="tonal"
                  size="xs"
                  onPress={() => {
                    jumpToTime(ev.t);
                    navigateTo("studio");
                  }}
                />
              </Surface>
            ));
          }}
        </View>
      </Scroll>
    </Surface>
  );
}
