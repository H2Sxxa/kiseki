import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import { Activity } from "nsh-icon-lucide";
import { studioSnap } from "../store/studioStore";
import { iconClass, studioTokens, Surface } from "../ui";

/** Floating widget displaying which `.dmk` lines are currently emitting at `simTime`. */
export function ExecutionWidget() {
  return (
    <Surface variant="float" style={{ padding: 12, gap: 6 }}>
      <View
        style={{
          flexDirection: "row",
          justifyContent: "space-between",
          alignItems: "center",
        }}
      >
        <View style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
          <Icon
            icon={Activity}
            size={13}
            strokeWidth={1.8}
            class={iconClass("secondary")}
          />
          <Text
            style={{
              fontSize: 11.5,
              fontWeight: "600",
              color: studioTokens().text.secondary,
            }}
          >
            {() => t("exec.title")}
          </Text>
        </View>
        <Text style={{ fontSize: 11.5, color: studioTokens().text.primary }}>
          {() => t("exec.units", { count: studioSnap().activeUnits })}
        </Text>
      </View>

      {() => {
        const lines = studioSnap().activeLines;
        if (lines.length === 0) {
          return (
            <Text style={{ fontSize: 11, color: studioTokens().text.muted }}>
              {() => t("exec.idle")}
            </Text>
          );
        }
        return lines.map((item) => (
          <Surface
            variant="inset"
            style={{
              flexDirection: "row",
              justifyContent: "space-between",
              alignItems: "center",
              gap: 8,
              paddingTop: 6,
              paddingBottom: 6,
              paddingLeft: 9,
              paddingRight: 9,
            }}
          >
            <View
              style={{
                flexDirection: "row",
                alignItems: "center",
                gap: 6,
                flexShrink: 1,
              }}
            >
              <View
                style={{
                  width: 6,
                  height: 6,
                  borderRadius: 3,
                  backgroundColor: item.dotColor,
                }}
              />
              <Text style={{ fontSize: 11, color: studioTokens().text.primary }}>
                {`L${item.line} ${item.emitter}`}
              </Text>
            </View>
            <Text
              style={{ fontSize: 10.5, color: studioTokens().text.secondary }}
            >
              {item.phase.split(" ")[0]}
            </Text>
          </Surface>
        ));
      }}
    </Surface>
  );
}
