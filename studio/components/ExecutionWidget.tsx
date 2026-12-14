import { createMotion, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import { Activity } from "nsh-icon-lucide";
import { activeExecLines, activeUnitCount } from "../store/studioStore";
import { iconClass, M3_MOTION, M3_SPRING, studioTokens, Surface } from "../ui";

/** Compact floating widget displaying active `.dmk` / `.world` lines without overlapping text. */
export function ExecutionWidget() {
  const widgetMotion = createMotion({
    enter: M3_MOTION.widgetEnter,
    spring: M3_SPRING.defaultSpatial,
  });

  return (
    <Surface variant="float" style={{ padding: 9, gap: 5, ...widgetMotion.style }}>
      <View
        style={{
          flexDirection: "row",
          justifyContent: "space-between",
          alignItems: "center",
          gap: 8,
        }}
      >
        <View style={{ flexDirection: "row", alignItems: "center", gap: 5 }}>
          <Icon
            icon={Activity}
            size={12.5}
            strokeWidth={1.8}
            class={iconClass("secondary")}
          />
          <Text
            style={{
              fontSize: 11,
              fontWeight: "600",
              color: studioTokens().text.secondary,
            }}
          >
            {() => t("exec.title")}
          </Text>
        </View>
        <Text
          style={{
            fontSize: 11,
            fontWeight: "600",
            color: studioTokens().text.primary,
          }}
        >
          {() => t("exec.units", { count: activeUnitCount() })}
        </Text>
      </View>

      {() => {
        const lines = activeExecLines();
        if (lines.length === 0) {
          return (
            <Text style={{ fontSize: 10.5, color: studioTokens().text.muted }}>
              {() => t("exec.idle")}
            </Text>
          );
        }
        const visible = lines.slice(0, 4);
        const hiddenCount = lines.length - visible.length;
        return (
          <View style={{ gap: 3 }}>
            {visible.map((item) => (
              <View
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 6,
                  paddingTop: 2,
                  paddingBottom: 2,
                  overflow: "hidden",
                }}
              >
                <View
                  style={{
                    width: 5,
                    height: 5,
                    borderRadius: 2.5,
                    backgroundColor: item.dotColor,
                    flexShrink: 0,
                  }}
                />
                <Text
                  style={{
                    fontSize: 10,
                    color: studioTokens().text.muted,
                    flexShrink: 0,
                  }}
                >
                  {`L${item.line}`}
                </Text>
                <Text
                  class="truncate"
                  style={{
                    flex: 1,
                    minWidth: 0,
                    fontSize: 11,
                    color: studioTokens().text.primary,
                  }}
                >
                  {item.emitter}
                </Text>
              </View>
            ))}
            {hiddenCount > 0 ? (
              <Text
                style={{
                  fontSize: 10,
                  color: studioTokens().text.muted,
                  paddingLeft: 11,
                }}
              >
                {`+${hiddenCount} more`}
              </Text>
            ) : null}
          </View>
        );
      }}
    </Surface>
  );
}
