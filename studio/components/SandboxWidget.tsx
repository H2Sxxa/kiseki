import { createMotion, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button, Card, Divider, Icon } from "nsh-m3";
import { PUBLIC } from "nsh-m3/icons/outlined";
import {
  activeWorldIndex,
  activeWorldName,
  lipschitzBound,
  openActiveWorldFile,
  replayEventCount,
  voxelCount,
  wallClampedCount,
  worldEntities,
} from "../store/studioStore";
import { M3_MOTION, M3_SPRING } from "../ui";

/** Compact floating widget inspecting the active programmable `.world` scenario & SDF telemetry. */
export function SandboxWidget() {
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
          gap: 6,
        }}
      >
        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            gap: 6,
            flex: 1,
            minWidth: 0,
            overflow: "hidden",
          }}
        >
          <Icon
            source={PUBLIC}
            size={15}
            class="text-m3-primary"
          />
          <Text
            class="truncate text-m3-on-surface"
            style={{ flex: 1, minWidth: 0, fontSize: 11.5, fontWeight: "600" }}
          >
            {() => activeWorldName() || t("world.empty")}
          </Text>
        </View>
        <Button
          label={
            activeWorldIndex() >= 0
              ? t("sandbox.editWorld")
              : t("editor.newWorldShort")
          }
          variant="tonal"
          size={24}
          onPress={openActiveWorldFile}
        />
      </View>

      <Divider />

      {/* Compact single-container key-value telemetry */}
      <View style={{ gap: 4 }}>
        {() => {
          const entities = worldEntities();
          if (entities.length === 0) return null;
          return entities.slice(0, 2).map((e) => (
            <View
              style={{
                flexDirection: "row",
                justifyContent: "space-between",
                alignItems: "center",
                gap: 8,
              }}
            >
              <Text
                class="truncate text-m3-on-surface-variant"
                style={{ flex: 1, minWidth: 0, fontSize: 10.5 }}
              >
                {e.name}
              </Text>
              <Text
                class="text-m3-on-surface"
                style={{ fontSize: 10.5, fontFamily: "monospace", flexShrink: 0 }}
              >
                {`${e.pose[0].toFixed(1)}, ${e.pose[1].toFixed(1)}, ${e.pose[2].toFixed(1)}`}
              </Text>
            </View>
          ));
        }}

        <View
          style={{
            flexDirection: "row",
            justifyContent: "space-between",
            alignItems: "center",
            gap: 8,
          }}
        >
          <Text class="text-m3-on-surface-variant" style={{ fontSize: 11 }}>
            {() => t("sandbox.voxels")}
          </Text>
          <Text class="text-m3-on-surface" style={{ fontSize: 11, fontFamily: "monospace" }}>
            {() => String(voxelCount())}
          </Text>
        </View>

        <View
          style={{
            flexDirection: "row",
            justifyContent: "space-between",
            alignItems: "center",
            gap: 8,
          }}
        >
          <Text class="text-m3-on-surface-variant" style={{ fontSize: 11 }}>
            {() => t("sandbox.clamped")}
          </Text>
          <Text class="text-m3-primary" style={{ fontSize: 11, fontFamily: "monospace" }}>
            {() => String(wallClampedCount())}
          </Text>
        </View>

        <View
          style={{
            flexDirection: "row",
            justifyContent: "space-between",
            alignItems: "center",
            gap: 8,
          }}
        >
          <Text class="text-m3-on-surface-variant" style={{ fontSize: 11 }}>
            {() => t("sandbox.lipschitz")}
          </Text>
          <Text class="text-m3-on-surface" style={{ fontSize: 11, fontFamily: "monospace" }}>
            {() => lipschitzBound().toFixed(2)}
          </Text>
        </View>

        <View
          style={{
            flexDirection: "row",
            justifyContent: "space-between",
            alignItems: "center",
            gap: 8,
          }}
        >
          <Text class="text-m3-on-surface-variant" style={{ fontSize: 11 }}>
            {() => t("sandbox.eventLog")}
          </Text>
          <Text class="text-m3-on-surface" style={{ fontSize: 11, fontFamily: "monospace" }}>
            {() => String(replayEventCount())}
          </Text>
        </View>
      </View>
    </Card>
  );
}
