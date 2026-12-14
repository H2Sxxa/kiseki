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
import {
  STUDIO_RADIUS,
  StudioButton,
  StudioSwitch,
  studioTokens,
  Surface,
} from "../../ui";
import { JsonCodeBlock } from "./JsonCodeBlock";
import {
  SettingsDivider,
  SettingsRow,
  SettingsSectionHeader,
} from "./SettingsPrimitives";

const MCP_TOOL_NAMES = [
  "get_guide",
  "validate_dmk",
  "validate_world",
  "inspect_spell",
  "list_workspace_assets",
  "studio_status",
  "studio_open_scene",
  "studio_control",
];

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
    <View style={{ gap: 18 }}>
      <View
        style={{
          flexDirection: "row",
          alignItems: "flex-start",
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
        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            gap: 6,
            paddingLeft: 10,
            paddingRight: 10,
            height: 26,
            borderRadius: STUDIO_RADIUS.pill,
            backgroundColor: studioTokens().surface.high,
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
            style={{
              fontSize: 11,
              fontWeight: "500",
              color: mcpRunning()
                ? studioTokens().text.primary
                : studioTokens().text.muted,
            }}
          >
            {() =>
              mcpRunning()
                ? t("settings.mcp.statusRunning", {
                    addr: mcpAddr(),
                  })
                : t("settings.mcp.statusStopped")
            }
          </Text>
        </View>
      </View>

      <Surface variant="inset" style={{ padding: 18, gap: 14 }}>
        <StudioSwitch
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
            style={{
              width: 86,
              height: 28,
              paddingLeft: 8,
              paddingRight: 8,
              borderRadius: STUDIO_RADIUS.md,
              backgroundColor: studioTokens().surface.high,
              color: studioTokens().text.primary,
              fontSize: 12,
            }}
          />
          <StudioButton
            label={t("settings.mcp.apply")}
            variant="tonal"
            size="sm"
            onPress={applyMcpPort}
          />
        </SettingsRow>

        <If when={Boolean(mcpError() || mcpFeedback())}>
          <Text
            style={{
              fontSize: 11.5,
              color: mcpError() ? studioTokens().status.danger : "#34d399",
            }}
          >
            {() => mcpError() || mcpFeedback()}
          </Text>
        </If>
      </Surface>

      <Surface variant="inset" style={{ padding: 18, gap: 10 }}>
        <Text
          style={{
            fontSize: 13,
            fontWeight: "600",
            color: studioTokens().text.primary,
          }}
        >
          {() => t("settings.mcp.configHeading")}
        </Text>
        <Text
          style={{
            fontSize: 11.5,
            color: studioTokens().text.muted,
          }}
        >
          {() => t("settings.mcp.configDesc")}
        </Text>

        <JsonCodeBlock
          code={buildMcpClientConfigJson(mcpPort())}
          badge={`JSON · ${buildMcpEndpointUrl(mcpPort())}`}
          copyState={copyState()}
          onCopy={copyConfig}
        />

        <SettingsDivider />

        <Text
          style={{
            fontSize: 12,
            fontWeight: "500",
            color: studioTokens().text.secondary,
          }}
        >
          {() => t("settings.mcp.toolsHeading")}
        </Text>
        <View
          style={{
            flexDirection: "row",
            flexWrap: "wrap",
            gap: 6,
          }}
        >
          {MCP_TOOL_NAMES.map((name) => (
            <View
              style={{
                paddingLeft: 8,
                paddingRight: 8,
                height: 22,
                borderRadius: STUDIO_RADIUS.sm,
                backgroundColor: studioTokens().surface.high,
                justifyContent: "center",
              }}
            >
              <Text
                style={{
                  fontSize: 11,
                  fontFamily: "monospace",
                  color: studioTokens().text.secondary,
                }}
              >
                {name}
              </Text>
            </View>
          ))}
        </View>
      </Surface>
    </View>
  );
}
