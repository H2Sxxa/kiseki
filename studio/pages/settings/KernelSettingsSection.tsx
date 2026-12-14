import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import { SlidersHorizontal } from "nsh-icon-lucide";
import {
  kirVersion,
  lipschitzBound,
  replayEventCount,
  workspaceFiles,
} from "../../store/studioStore";
import { iconClass, studioTokens, Surface } from "../../ui";
import { SettingsSectionHeader } from "./SettingsPrimitives";

/** Live kernel version, Lipschitz bound, replay event count, and renderer diagnostics. */
export function KernelSettingsSection() {
  return (
    <View style={{ gap: 12 }}>
      <SettingsSectionHeader
        title={() => t("settings.kernel.heading")}
        desc={() => t("settings.kernel.desc")}
      />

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
        <Text
          style={{
            fontSize: 11.5,
            color: studioTokens().text.muted,
          }}
        >
          {() => t("settings.kernel.renderer")}
        </Text>
      </Surface>
    </View>
  );
}
