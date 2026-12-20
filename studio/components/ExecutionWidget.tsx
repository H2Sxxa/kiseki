import { createMotion, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Badge, Card, Divider, Icon } from "nsh-m3";
import { MONITORING } from "nsh-m3/icons/outlined";
import { activeExecLines, activeUnitCount } from "../store/studioStore";
import { M3_MOTION, M3_SPRING } from "../ui";

/** Compact floating widget displaying active `.dmk` / `.world` lines without overlapping text. */
export function ExecutionWidget() {
  const widgetMotion = createMotion({
    enter: M3_MOTION.widgetEnter,
    spring: M3_SPRING.defaultSpatial,
  });

  return (
    <Card
      variant="elevated"
      containerColor="surfaceContainerHigh"
      shape="large"
      elevation="level2"
      style={{ padding: 11, gap: 7, ...widgetMotion.style }}
    >
      <View
        style={{
          flexDirection: "row",
          justifyContent: "space-between",
          alignItems: "center",
          gap: 8,
        }}
      >
        <View style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
          <Icon
            source={MONITORING}
            size={15}
            class="text-m3-primary"
          />
          <Text
            class="text-m3-on-surface"
            style={{ fontSize: 11.5, fontWeight: "600" }}
          >
            {() => t("exec.title")}
          </Text>
        </View>
        <Badge
          label={t("exec.units", { count: activeUnitCount() })}
          containerColor="primaryContainer"
          contentColor="onPrimaryContainer"
          inline
        />
      </View>

      <Divider />

      {() => {
        const lines = activeExecLines();
        if (lines.length === 0) {
          return (
            <Text class="text-m3-on-surface-variant" style={{ fontSize: 11 }}>
              {() => t("exec.idle")}
            </Text>
          );
        }
        const visible = lines.slice(0, 4);
        const hiddenCount = lines.length - visible.length;
        return (
          <View style={{ gap: 4 }}>
            {visible.map((item) => (
              <View
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 6,
                  paddingVertical: 1,
                  overflow: "hidden",
                }}
              >
                <View
                  style={{
                    width: 6,
                    height: 6,
                    borderRadius: 3,
                    backgroundColor: item.dotColor,
                    flexShrink: 0,
                  }}
                />
                <Text
                  class="text-m3-on-surface-variant"
                  style={{ fontSize: 10.5, fontFamily: "monospace", flexShrink: 0 }}
                >
                  {`L${item.line}`}
                </Text>
                <Text
                  class="truncate text-m3-on-surface"
                  style={{ flex: 1, minWidth: 0, fontSize: 11 }}
                >
                  {item.emitter}
                </Text>
              </View>
            ))}
            {hiddenCount > 0 ? (
              <Text
                class="text-m3-on-surface-variant"
                style={{ fontSize: 10.5, paddingLeft: 12 }}
              >
                {`+${hiddenCount} more`}
              </Text>
            ) : null}
          </View>
        );
      }}
    </Card>
  );
}
