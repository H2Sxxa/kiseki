import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import { Globe } from "nsh-icon-lucide";
import {
  activeWorldIndex,
  openActiveWorldFile,
  studioSnap,
  worldBindingSource,
} from "../store/studioStore";
import { iconClass, StudioButton, studioTokens, Surface } from "../ui";

/** Floating widget inspecting the active programmable `.world` scenario, evaluated entities, and SDF `t_wall` telemetry. */
export function SandboxWidget() {
  return (
    <Surface variant="float" style={{ padding: 12, gap: 7 }}>
      <View
        style={{
          flexDirection: "row",
          justifyContent: "space-between",
          alignItems: "center",
        }}
      >
        <View style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
          <Icon
            icon={Globe}
            size={13}
            strokeWidth={1.8}
            class={iconClass("primary")}
          />
          <Text
            class="truncate"
            style={{
              fontSize: 11.5,
              fontWeight: "600",
              color: studioTokens().text.primary,
            }}
          >
            {() => {
              const name = studioSnap().worldName;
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

      {/* Evaluated analytical f64 entities */}
      <Surface
        variant="inset"
        style={{
          paddingTop: 6,
          paddingBottom: 6,
          paddingLeft: 9,
          paddingRight: 9,
          gap: 4,
        }}
      >
        {() => {
          const entities = studioSnap().entities;
          if (entities.length === 0) {
            return (
              <Text style={{ fontSize: 11, color: studioTokens().text.muted }}>
                {t("sandbox.noEntities")}
              </Text>
            );
          }
          return entities.slice(0, 3).map((e) => (
            <View
              style={{
                flexDirection: "row",
                justifyContent: "space-between",
                alignItems: "center",
              }}
            >
              <Text
                style={{ fontSize: 11, color: studioTokens().text.secondary }}
              >
                {e.name}
              </Text>
              <Text style={{ fontSize: 11, color: studioTokens().text.primary }}>
                {`${e.pose[0].toFixed(1)}, ${e.pose[1].toFixed(1)}, ${e.pose[2].toFixed(1)}`}
              </Text>
            </View>
          ));
        }}
      </Surface>

      {/* Voxels & t_wall clamped telemetry */}
      <Surface
        variant="inset"
        style={{
          flexDirection: "row",
          justifyContent: "space-between",
          alignItems: "center",
          paddingTop: 6,
          paddingBottom: 6,
          paddingLeft: 9,
          paddingRight: 9,
        }}
      >
        <Text style={{ fontSize: 11, color: studioTokens().text.secondary }}>
          {() => t("sandbox.voxels", { count: studioSnap().voxelCount })}
        </Text>
        <Text style={{ fontSize: 11, color: studioTokens().accent.primary }}>
          {() => t("sandbox.tWall", { count: studioSnap().wallClamped })}
        </Text>
      </Surface>

      {/* Lipschitz L & ReplayLog count */}
      <Surface
        variant="inset"
        style={{
          flexDirection: "row",
          justifyContent: "space-between",
          alignItems: "center",
          paddingTop: 6,
          paddingBottom: 6,
          paddingLeft: 9,
          paddingRight: 9,
        }}
      >
        <Text style={{ fontSize: 11, color: studioTokens().text.secondary }}>
          {() => t("sandbox.lipschitzLog")}
        </Text>
        <Text style={{ fontSize: 11, color: studioTokens().text.primary }}>
          {() =>
            `${studioSnap().lipschitzBound.toFixed(2)} · ${t("sandbox.events", { count: studioSnap().replayEvents })}`
          }
        </Text>
      </Surface>
    </Surface>
  );
}
