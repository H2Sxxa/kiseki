import { createMotion, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import { Globe } from "nsh-icon-lucide";
import {
  activeWorldIndex,
  activeWorldName,
  lipschitzBound,
  openActiveWorldFile,
  replayEventCount,
  voxelCount,
  wallClampedCount,
  worldBindingSource,
  worldEntities,
} from "../store/studioStore";
import {
  iconClass,
  M3_MOTION,
  M3_SPRING,
  StudioButton,
  studioTokens,
  Surface,
} from "../ui";

/** Compact floating widget inspecting the active programmable `.world` scenario & SDF telemetry. */
export function SandboxWidget() {
  const widgetMotion = createMotion({
    enter: M3_MOTION.widgetEnter,
    spring: M3_SPRING.defaultSpatial,
  });

  return (
    <Surface variant="float" style={{ padding: 9, gap: 6, ...widgetMotion.style }}>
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
            gap: 5,
            flex: 1,
            minWidth: 0,
            overflow: "hidden",
          }}
        >
          <Icon
            icon={Globe}
            size={12.5}
            strokeWidth={1.8}
            class={iconClass("primary")}
          />
          <Text
            class="truncate"
            style={{
              flex: 1,
              minWidth: 0,
              fontSize: 11,
              fontWeight: "600",
              color: studioTokens().text.primary,
            }}
          >
            {() => {
              const name = activeWorldName();
              const tag = t(`world.binding.${worldBindingSource()}`);
              return name ? `${name} · ${tag}` : t("world.empty");
            }}
          </Text>
        </View>
        <StudioButton
          label={
            activeWorldIndex() >= 0
              ? t("sandbox.editWorld")
              : t("editor.newWorldShort")
          }
          variant="chip"
          size="xs"
          onPress={openActiveWorldFile}
        />
      </View>

      {/* Compact single-container key-value telemetry */}
      <View style={{ gap: 3 }}>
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
                class="truncate"
                style={{
                  flex: 1,
                  minWidth: 0,
                  fontSize: 10.5,
                  color: studioTokens().text.secondary,
                }}
              >
                {e.name}
              </Text>
              <Text
                style={{
                  fontSize: 10.5,
                  color: studioTokens().text.primary,
                  flexShrink: 0,
                }}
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
          <Text style={{ fontSize: 10.5, color: studioTokens().text.secondary }}>
            {() => t("sandbox.voxels", { count: voxelCount() })}
          </Text>
          <Text style={{ fontSize: 10.5, color: studioTokens().accent.primary }}>
            {() => t("sandbox.tWall", { count: wallClampedCount() })}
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
          <Text style={{ fontSize: 10.5, color: studioTokens().text.secondary }}>
            {() => t("sandbox.lipschitzLog")}
          </Text>
          <Text style={{ fontSize: 10.5, color: studioTokens().text.primary }}>
            {() =>
              `${lipschitzBound().toFixed(2)} · ${t("sandbox.events", { count: replayEventCount() })}`
            }
          </Text>
        </View>
      </View>
    </Surface>
  );
}
