import { KisekiStudio } from "kiseki-studio-native";
import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button, Icon, Menu, MenuItem } from "nsh-m3";
import {
  AUTO_FIX_HIGH,
  CHECK,
  EXPAND_MORE,
  MEMORY,
  SPEED,
} from "nsh-m3/icons/outlined";
import {
  accelerationMode,
  kirVersion,
  rendererStatus,
  setAccelerationMode,
  lipschitzBound,
  replayEventCount,
  workspaceFiles,
} from "../../store/studioStore";
import {
  SettingsCard,
  SettingsDivider,
  SettingsRow,
  SettingsSectionHeader,
} from "./SettingsPrimitives";

function DiagnosticRow(props: { label: () => string; value: () => string }) {
  return (
    <View
      style={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 16,
        paddingHorizontal: 20,
        paddingVertical: 12,
      }}
    >
      <Text class="text-m3-on-surface-variant" style={{ fontSize: 13 }}>
        {props.label}
      </Text>
      <Text
        class="text-m3-on-surface"
        style={{ fontSize: 13, fontFamily: "monospace", fontWeight: "500" }}
      >
        {props.value}
      </Text>
    </View>
  );
}

/** Live kernel version, Lipschitz bound, replay event count, and renderer diagnostics. */
export function KernelSettingsSection() {
  const hasGpu = KisekiStudio.hasGpuApi();
  const unsupported = () => !hasGpu || rendererStatus()?.computeSupported === false;
  const modeOptions = () => [
    { value: "auto" as const, title: t("settings.kernel.auto"), icon: AUTO_FIX_HIGH, disabled: false },
    { value: "cpu" as const, title: "CPU", icon: MEMORY, disabled: false },
    { value: "gpu" as const, title: "GPU", icon: SPEED, disabled: unsupported() },
  ];
  const currentOption = () =>
    modeOptions().find((item) => item.value === accelerationMode()) ?? modeOptions()[0];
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
    <View style={{ gap: 28 }}>
      <View style={{ gap: 12 }}>
        <SettingsSectionHeader
          title={() => t("settings.kernel.heading")}
          desc={() => t("settings.kernel.desc")}
        />

        <SettingsCard>
          <SettingsRow
            title={() => t("settings.kernel.acceleration")}
            description={modeDescription}
          >
            <Menu
              placement="bottom"
              align="end"
              trigger={
                <Button
                  variant="tonal"
                  size="small"
                  leadingIcon={<Icon source={currentOption().icon} size={17} />}
                  trailingIcon={<Icon source={EXPAND_MORE} size={17} />}
                  label={currentOption().title}
                />
              }
            >
              {modeOptions().map((item) => (
                <MenuItem
                  label={item.title}
                  role="menuitemradio"
                  checked={accelerationMode() === item.value}
                  disabled={item.disabled}
                  leadingIcon={<Icon source={item.icon} size={18} />}
                  trailingIcon={
                    accelerationMode() === item.value
                      ? <Icon source={CHECK} size={18} />
                      : undefined
                  }
                  onSelect={() => {
                    if (!item.disabled) setAccelerationMode(item.value);
                  }}
                />
              ))}
            </Menu>
          </SettingsRow>

          <SettingsDivider />

          <DiagnosticRow
            label={() => t("settings.kernel.deviceLabel")}
            value={() => {
              const status = rendererStatus();
              if (!status) return t(hasGpu ? "settings.kernel.pending" : "player.noWebGpu");
              return t("settings.kernel.device", {
                device: status.device || "—",
                backend: status.backend,
              });
            }}
          />

          <SettingsDivider />

          <DiagnosticRow
            label={() => t("settings.kernel.lastPathLabel")}
            value={lastPath}
          />

          <SettingsDivider />

          <DiagnosticRow
            label={() => t("settings.kernel.computeLabel")}
            value={() =>
              unsupported()
                ? t("settings.kernel.unsupported")
                : rendererStatus() ? t("settings.kernel.supported") : "—"
            }
          />
        </SettingsCard>
      </View>

      <View style={{ gap: 12 }}>
        <SettingsSectionHeader title={() => t("settings.kernel.runtime")} />
        <SettingsCard>
          <DiagnosticRow
            label={() => t("settings.kernel.kirLabel")}
            value={() => `v${kirVersion()}`}
          />
          <SettingsDivider />
          <DiagnosticRow
            label={() => t("settings.kernel.filesLabel")}
            value={() => String(workspaceFiles().length)}
          />
          <SettingsDivider />
          <DiagnosticRow
            label={() => t("settings.kernel.lipschitzLabel")}
            value={() => lipschitzBound().toFixed(2)}
          />
          <SettingsDivider />
          <DiagnosticRow
            label={() => t("settings.kernel.eventsLabel")}
            value={() => String(replayEventCount())}
          />
        </SettingsCard>
      </View>
    </View>
  );
}
