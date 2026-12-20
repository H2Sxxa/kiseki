import { cleanup, Clipboard, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { t } from "nsh/i18n";
import {
  mcpAddr,
  mcpEnabled,
  mcpError,
  mcpPort,
  mcpRunning,
  setMcpBridge,
} from "../../store/studioStore";
import { Button, Card } from "nsh-m3";
import { STUDIO_RADIUS, studioTokens } from "../../ui";
import { JsonCodeBlock } from "./JsonCodeBlock";
import {
  SettingsCard,
  SettingsDivider,
  SettingsRow,
  SettingsSectionHeader,
  SettingsSwitchRow,
} from "./SettingsPrimitives";

function buildMcpEndpointUrl(port: number): string {
  return `http://127.0.0.1:${port}/mcp`;
}

function buildMcpClientConfigJson(port: number): string {
  return JSON.stringify(
    {
      mcpServers: {
        kiseki: {
          url: buildMcpEndpointUrl(port),
        },
      },
    },
    null,
    2,
  );
}

/** Studio loopback MCP server toggle, port configuration, client snippet, and tool list. */
export function McpSettingsSection() {
  const portDraft = signal<string>(String(mcpPort()));
  const mcpFeedback = signal<string>("");
  const copyState = signal<"idle" | "copied" | "failed">("idle");
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  cleanup(() => {
    if (copyTimer !== null) clearTimeout(copyTimer);
  });

  const applyMcpPort = () => {
    const parsed = Number.parseInt(portDraft().trim(), 10);
    if (!Number.isFinite(parsed) || parsed < 1024 || parsed > 65535) {
      mcpFeedback.set("1024–65535");
      return;
    }
    const err = setMcpBridge(mcpEnabled(), parsed);
    mcpFeedback.set(err ? err : t("settings.mcp.saved"));
  };

  const copyConfig = () => {
    const text = buildMcpClientConfigJson(mcpPort());
    if (copyTimer !== null) clearTimeout(copyTimer);
    Clipboard.writeText(text)
      .then((res) => {
        copyState.set(res === "failed" ? "failed" : "copied");
      })
      .catch(() => {
        copyState.set("failed");
      })
      .finally(() => {
        copyTimer = setTimeout(() => {
          copyTimer = null;
          copyState.set("idle");
        }, 1800);
      });
  };

  return (
    <View style={{ gap: 24 }}>
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 16,
        }}
      >
        <View style={{ flex: 1, minWidth: 0 }}>
          <SettingsSectionHeader
            title={() => t("settings.mcp.heading")}
            desc={() => t("settings.mcp.desc")}
          />
        </View>
        <Card
          variant="filled"
          containerColor="surfaceContainerHigh"
          shape="full"
          elevation={0}
          style={{
            flexDirection: "row",
            alignItems: "center",
            gap: 6,
            paddingLeft: 12,
            paddingRight: 12,
            height: 28,
            flexShrink: 0,
          }}
        >
          <View
            style={{
              width: 7,
              height: 7,
              borderRadius: 4,
              backgroundColor: mcpRunning()
                ? "#34d399"
                : studioTokens().text.muted,
            }}
          />
          <Text
            class={mcpRunning() ? "text-m3-on-surface" : "text-m3-on-surface-variant"}
            style={{ fontSize: 11.5, fontWeight: "500" }}
          >
            {() =>
              mcpRunning()
                ? t("settings.mcp.statusRunning", {
                    addr: mcpAddr(),
                  })
                : t("settings.mcp.statusStopped")
            }
          </Text>
        </Card>
      </View>

      <SettingsCard>
        <SettingsSwitchRow
          label={t("settings.mcp.enable")}
          description={t("settings.mcp.enableDesc")}
          checked={mcpEnabled()}
          onChange={(enabled) => {
            const err = setMcpBridge(enabled, mcpPort());
            mcpFeedback.set(err);
          }}
        />

        <SettingsDivider />

        <SettingsRow
          title={() => t("settings.mcp.port")}
          description={() => t("settings.mcp.portDesc")}
        >
          <Input
            value={portDraft()}
            onChange={({ value }) => {
              portDraft.set(value);
              mcpFeedback.set("");
            }}
            onSubmit={applyMcpPort}
            class="bg-m3-surface-container-high text-m3-on-surface border-m3-outline-variant"
            style={{
              width: 92,
              height: 36,
              paddingLeft: 10,
              paddingRight: 10,
              borderRadius: STUDIO_RADIUS.md,
              borderWidth: 1,
              fontSize: 13,
            }}
          />
          <Button
            label={t("settings.mcp.apply")}
            variant="tonal"
            size="small"
            onPress={applyMcpPort}
          />
        </SettingsRow>

        <If when={Boolean(mcpError() || mcpFeedback())}>
          <View style={{ paddingHorizontal: 20, paddingBottom: 12 }}>
            <Text
              style={{
                fontSize: 12,
                color: mcpError() ? studioTokens().status.danger : "#34d399",
              }}
            >
              {() => mcpError() || mcpFeedback()}
            </Text>
          </View>
        </If>
      </SettingsCard>

      <SettingsCard style={{ paddingHorizontal: 20, paddingVertical: 18, gap: 12 }}>
        <View style={{ gap: 3 }}>
          <Text
            class="text-m3-on-surface"
            style={{ fontSize: 14, fontWeight: "600" }}
          >
            {() => t("settings.mcp.configHeading")}
          </Text>
          <Text class="text-m3-on-surface-variant" style={{ fontSize: 12 }}>
            {() => t("settings.mcp.configDesc")}
          </Text>
        </View>

        <JsonCodeBlock
          code={buildMcpClientConfigJson(mcpPort())}
          badge={`JSON · ${buildMcpEndpointUrl(mcpPort())}`}
          copyState={copyState()}
          onCopy={copyConfig}
        />
      </SettingsCard>
    </View>
  );
}
