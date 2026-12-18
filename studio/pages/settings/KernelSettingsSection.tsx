import { KisekiStudio } from "kiseki-studio-native";
import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import { Cpu, Gpu, SlidersHorizontal, WandSparkles } from "nsh-icon-lucide";
import {
  accelerationMode,
  kirVersion,
  rendererStatus,
  setAccelerationMode,
  lipschitzBound,
  replayEventCount,
  workspaceFiles,
} from "../../store/studioStore";
import { iconClass, StudioSelect, studioTokens, Surface } from "../../ui";
import { SettingsDivider, SettingsRow, SettingsSectionHeader } from "./SettingsPrimitives";

/** Live kernel version, Lipschitz bound, replay event count, and renderer diagnostics. */
export function KernelSettingsSection() {
  const hasGpu = KisekiStudio.hasGpuApi();
  const unsupported = () => !hasGpu || rendererStatus()?.computeSupported === false;
  const modeDescription = () => {
    if (unsupported()) return t("settings.kernel.unavailable");
    switch (accelerationMode()) {
      case "auto":
        return t("settings.kernel.autoDesc");
      case "cpu":
        return t("settings.kernel.cpuDesc");
      case "gpu":
        return t("settings.kernel.gpuDesc");
    }
  };
  const lastPath = () => {
    switch (rendererStatus()?.path) {
      case "cpu":
        return "CPU";
      case "gpu":
        return "GPU Compute";
      case "idle":
        return t("settings.kernel.idle");
      default:
        return "—";
    }
  };

  return (
    <View style={{ gap: 12 }}>
      <SettingsSectionHeader
        title={() => t("settings.kernel.heading")}
        desc={() => t("settings.kernel.desc")}
      />

      <Surface variant="inset" style={{ padding: 18, gap: 12 }}>
        <SettingsRow
          title={() => t("settings.kernel.acceleration")}
          description={modeDescription}
        >
          <StudioSelect
            label={t("settings.kernel.acceleration")}
            value={accelerationMode()}
            items={[
              { value: "auto", title: t("settings.kernel.auto"), icon: WandSparkles },
              { value: "cpu", title: "CPU", icon: Cpu },
              { value: "gpu", title: "GPU", icon: Gpu, disabled: unsupported() },
            ]}
            onChange={setAccelerationMode}
          />
        </SettingsRow>
        <SettingsDivider />
        <Text style={{ fontSize: 12, color: studioTokens().text.secondary }}>
          {() => {
            const status = rendererStatus();
            if (!status) return t(hasGpu ? "settings.kernel.pending" : "player.noWebGpu");
            return t("settings.kernel.device", {
              device: status.device || "—",
              backend: status.backend,
            });
          }}
        </Text>
        <Text style={{ fontSize: 12, color: studioTokens().text.secondary }}>
          {() =>
            t("settings.kernel.execution", {
              path: lastPath(),
              support: unsupported()
                ? t("settings.kernel.unsupported")
                : rendererStatus() ? t("settings.kernel.supported") : "—",
            })
          }
        </Text>
      </Surface>

      <Surface variant="inset" style={{ padding: 18, gap: 10 }}>
        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            gap: 7,
          }}
        >
          <Icon
            icon={SlidersHorizontal}
            size={14}
            strokeWidth={1.8}
            class={iconClass("primary")}
          />
          <Text
            style={{
              fontSize: 13,
              fontWeight: "600",
              color: studioTokens().text.primary,
            }}
          >
            {() => t("settings.kernel.runtime")}
          </Text>
        </View>
        <Text
          style={{
            fontSize: 12,
            color: studioTokens().text.secondary,
          }}
        >
          {() =>
            t("settings.kernel.meta1", {
              version: kirVersion(),
              files: workspaceFiles().length,
            })
          }
        </Text>
        <Text
          style={{
            fontSize: 12,
            color: studioTokens().text.secondary,
          }}
        >
          {() =>
            t("settings.kernel.meta2", {
              lipschitz: lipschitzBound().toFixed(2),
              events: replayEventCount(),
            })
          }
        </Text>
      </Surface>
    </View>
  );
}
