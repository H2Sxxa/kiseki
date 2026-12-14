import { locale, Scroll, signal, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Input } from "nsh/base";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import {
  Activity,
  Boxes,
  FileCode,
  Globe,
  Monitor,
  Moon,
  Orbit,
  Plug,
  Settings,
  SlidersHorizontal,
  Sun,
} from "nsh-icon-lucide";
import {
  editorAutoSave,
  editorFontSize,
  editorIndentGuides,
  editorLineNumbers,
  editorLiveExecHighlight,
  editorParamHints,
  editorSoftWrap,
  isEditorOpen,
  isExecWidgetVisible,
  isFileTreeOpen,
  isPlayerOpen,
  isSandboxWidgetVisible,
  isTimelineVisible,
  navigateTo,
  setAutoOrbit,
  setEditorAutoSave,
  setEditorFontSize,
  setEditorIndentGuides,
  setEditorLineNumbers,
  setEditorLiveExecHighlight,
  setEditorParamHints,
  setEditorSoftWrap,
  setLocalePreference,
  setMcpBridge,
  setRenderStyle,
  setShowGrid,
  setThemePreference,
  studioSnap,
  themePreference,
  toggleEditorPanel,
  toggleExecWidget,
  toggleFileTreePanel,
  togglePlayerPanel,
  toggleSandboxWidget,
  toggleTimelineDock,
} from "../store/studioStore";
import {
  iconClass,
  STUDIO_RADIUS,
  studioTokens,
  StudioButton,
  StudioSwitch,
  Surface,
} from "../ui";

type SettingsSection = "general" | "editor" | "widgets" | "mcp" | "kernel";

const FONT_SIZE_OPTIONS = [11, 12, 13, 14, 16];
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

function SettingsSectionHeader(props: { title: () => string; desc: () => string }) {
  return (
    <View style={{ gap: 4 }}>
      <Text
        style={{
          fontSize: 17,
          fontWeight: "600",
          color: studioTokens().text.primary,
        }}
      >
        {props.title}
      </Text>
      <Text
        style={{
          fontSize: 12,
          color: studioTokens().text.secondary,
        }}
      >
        {props.desc}
      </Text>
    </View>
  );
}

function SettingsRow(props: {
  title: () => string;
  description: () => string;
  children?: JSX.Element;
}) {
  return (
    <View
      style={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 20,
      }}
    >
      <View style={{ flex: 1, minWidth: 0, gap: 3 }}>
        <Text
          style={{
            fontSize: 13,
            fontWeight: "500",
            color: studioTokens().text.primary,
          }}
        >
          {props.title}
        </Text>
        <Text
          style={{
            fontSize: 11.5,
            color: studioTokens().text.muted,
          }}
        >
          {props.description}
        </Text>
      </View>
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          gap: 6,
          flexShrink: 0,
        }}
      >
        {props.children}
      </View>
    </View>
  );
}

function SettingsDivider() {
  return (
    <View
      style={{
        height: 1,
        backgroundColor: studioTokens().surface.high,
      }}
    />
  );
}

function buildMcpClientConfigJson(projectRoot: string, port: number): string {
  const envBlock =
    port !== 47321
      ? `,\n      "env": {\n        "KISEKI_STUDIO_BRIDGE_ADDR": "127.0.0.1:${port}"\n      }`
      : "";
  return `{\n  "mcpServers": {\n    "kiseki": {\n      "command": "cargo",\n      "args": ["run", "--quiet", "-p", "kiseki-mcp", "--bin", "kiseki-mcp"],\n      "cwd": "${projectRoot}"${envBlock}\n    }\n  }\n}`;
}

/** Two-column Studio Settings page with Theme, Viewport, Editor, Widgets, MCP Server & Kernel diagnostics. */
export function SettingsPage() {
  const section = signal<SettingsSection>("general");
  const portDraft = signal<string>(String(studioSnap().mcpPort));
  const mcpFeedback = signal<string>("");

  const sectionItems: {
    id: SettingsSection;
    label: () => string;
    icon: string;
  }[] = [
    { id: "general", label: () => t("settings.sec.general"), icon: Globe },
    { id: "editor", label: () => t("settings.sec.editor"), icon: FileCode },
    { id: "widgets", label: () => t("settings.sec.widgets"), icon: Boxes },
    { id: "mcp", label: () => t("settings.sec.mcp"), icon: Plug },
    { id: "kernel", label: () => t("settings.sec.kernel"), icon: Activity },
  ];

  const isZh = () => locale().toLowerCase().startsWith("zh");

  const applyMcpPort = () => {
    const parsed = Number.parseInt(portDraft().trim(), 10);
    if (!Number.isFinite(parsed) || parsed < 1024 || parsed > 65535) {
      mcpFeedback.set("1024–65535");
      return;
    }
    const err = setMcpBridge(studioSnap().mcpEnabled, parsed);
    mcpFeedback.set(err ? err : t("settings.mcp.saved"));
  };

  return (
    <Surface
      variant="panel"
      style={{
        flex: 1,
        flexDirection: "row",
        overflow: "hidden",
      }}
    >
      {/* Left Column: Settings Categories */}
      <View
        style={{
          width: 224,
          padding: 14,
          gap: 6,
          backgroundColor: studioTokens().surface.inset,
        }}
      >
        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            gap: 8,
            paddingLeft: 8,
            paddingBottom: 10,
          }}
        >
          <Icon
            icon={Settings}
            size={16}
            strokeWidth={1.8}
            class={iconClass("primary")}
          />
          <Text
            style={{
              fontSize: 14,
              fontWeight: "600",
              color: studioTokens().text.primary,
            }}
          >
            {() => t("settings.title")}
          </Text>
        </View>

        {sectionItems.map((item) => (
          <View
            onPress={() => section.set(item.id)}
            style={{
              height: 34,
              paddingLeft: 10,
              paddingRight: 10,
              borderRadius: STUDIO_RADIUS.md,
              flexDirection: "row",
              alignItems: "center",
              gap: 9,
              backgroundColor:
                section() === item.id
                  ? studioTokens().accent.primaryContainer
                  : "transparent",
            }}
          >
            <Icon
              icon={item.icon}
              size={15}
              strokeWidth={1.8}
              class={
                section() === item.id
                  ? iconClass("onPrimaryContainer")
                  : iconClass("secondary")
              }
            />
            <Text
              style={{
                fontSize: 12.5,
                fontWeight: section() === item.id ? "600" : "500",
                color:
                  section() === item.id
                    ? studioTokens().accent.onPrimaryContainer
                    : studioTokens().text.secondary,
              }}
            >
              {() => item.label()}
            </Text>
          </View>
        ))}

        <View style={{ flex: 1 }} />

        <StudioButton
          icon={Orbit}
          label={t("settings.back")}
          variant="tonal"
          size="md"
          onPress={() => navigateTo("studio")}
        />
      </View>

      {/* Right Column: Active Category Content */}
      <Scroll style={{ flex: 1, padding: 28 }}>
        <View style={{ gap: 22, maxWidth: 740, width: "100%" }}>
          {() => {
            const active = section();

            if (active === "general") {
              return (
                <View style={{ gap: 22 }}>
                  <View style={{ gap: 12 }}>
                    <SettingsSectionHeader
                      title={() => t("settings.general.heading")}
                      desc={() => t("settings.general.desc")}
                    />
                    <Surface variant="inset" style={{ padding: 18, gap: 14 }}>
                      <SettingsRow
                        title={() => t("settings.general.theme")}
                        description={() => t("settings.general.themeDesc")}
                      >
                        <StudioButton
                          icon={Moon}
                          label={t("settings.general.themeDark")}
                          variant="chip"
                          size="sm"
                          selected={themePreference() === "dark"}
                          onPress={() => setThemePreference("dark")}
                        />
                        <StudioButton
                          icon={Sun}
                          label={t("settings.general.themeLight")}
                          variant="chip"
                          size="sm"
                          selected={themePreference() === "light"}
                          onPress={() => setThemePreference("light")}
                        />
                        <StudioButton
                          icon={Monitor}
                          label={t("settings.general.themeSystem")}
                          variant="chip"
                          size="sm"
                          selected={themePreference() === "system"}
                          onPress={() => setThemePreference("system")}
                        />
                      </SettingsRow>

                      <SettingsDivider />

                      <SettingsRow
                        title={() => t("settings.general.language")}
                        description={() => t("settings.general.languageDesc")}
                      >
                        <StudioButton
                          label="简体中文"
                          variant="chip"
                          size="sm"
                          selected={isZh()}
                          onPress={() => setLocalePreference("zh-CN")}
                        />
                        <StudioButton
                          label="English"
                          variant="chip"
                          size="sm"
                          selected={!isZh()}
                          onPress={() => setLocalePreference("en-US")}
                        />
                      </SettingsRow>
                    </Surface>
                  </View>

                  <View style={{ gap: 12 }}>
                    <SettingsSectionHeader
                      title={() => t("settings.viewport.heading")}
                      desc={() => t("settings.viewport.desc")}
                    />
                    <Surface variant="inset" style={{ padding: 18, gap: 14 }}>
                      <SettingsRow
                        title={() => t("settings.viewport.renderStyle")}
                        description={() => t("settings.viewport.renderStyleDesc")}
                      >
                        <StudioButton
                          label={t("settings.viewport.style3d")}
                          variant="chip"
                          size="sm"
                          selected={studioSnap().renderStyle === "3d"}
                          onPress={() => setRenderStyle("3d")}
                        />
                        <StudioButton
                          label={t("settings.viewport.style2d")}
                          variant="chip"
                          size="sm"
                          selected={studioSnap().renderStyle === "2d"}
                          onPress={() => setRenderStyle("2d")}
                        />
                      </SettingsRow>

                      <SettingsDivider />

                      <StudioSwitch
                        label={t("settings.viewport.autoOrbit")}
                        description={t("settings.viewport.autoOrbitDesc")}
                        checked={studioSnap().autoOrbit}
                        onChange={setAutoOrbit}
                      />

                      <SettingsDivider />

                      <StudioSwitch
                        label={t("settings.viewport.grid")}
                        description={t("settings.viewport.gridDesc")}
                        checked={studioSnap().showGrid}
                        onChange={setShowGrid}
                      />
                    </Surface>
                  </View>
                </View>
              );
            }

            if (active === "editor") {
              return (
                <View style={{ gap: 12 }}>
                  <SettingsSectionHeader
                    title={() => t("settings.editor.heading")}
                    desc={() => t("settings.editor.desc")}
                  />

                  <Surface variant="inset" style={{ padding: 18, gap: 14 }}>
                    <StudioSwitch
                      label={t("settings.editor.autoSave")}
                      description={t("settings.editor.autoSaveDesc")}
                      checked={editorAutoSave()}
                      onChange={setEditorAutoSave}
                    />

                    <SettingsDivider />

                    <SettingsRow
                      title={() => t("settings.editor.fontSize")}
                      description={() => t("settings.editor.fontSizeDesc")}
                    >
                      {FONT_SIZE_OPTIONS.map((sz) => (
                        <StudioButton
                          label={`${sz}px`}
                          variant="chip"
                          size="xs"
                          selected={editorFontSize() === sz}
                          onPress={() => setEditorFontSize(sz)}
                        />
                      ))}
                    </SettingsRow>

                    <SettingsDivider />

                    <StudioSwitch
                      label={t("settings.editor.softWrap")}
                      description={t("settings.editor.softWrapDesc")}
                      checked={editorSoftWrap()}
                      onChange={setEditorSoftWrap}
                    />

                    <SettingsDivider />

                    <StudioSwitch
                      label={t("settings.editor.lineNumbers")}
                      description={t("settings.editor.lineNumbersDesc")}
                      checked={editorLineNumbers()}
                      onChange={setEditorLineNumbers}
                    />

                    <SettingsDivider />

                    <StudioSwitch
                      label={t("settings.editor.indentGuides")}
                      description={t("settings.editor.indentGuidesDesc")}
                      checked={editorIndentGuides()}
                      onChange={setEditorIndentGuides}
                    />

                    <SettingsDivider />

                    <StudioSwitch
                      label={t("settings.editor.liveHighlight")}
                      description={t("settings.editor.liveHighlightDesc")}
                      checked={editorLiveExecHighlight()}
                      onChange={setEditorLiveExecHighlight}
                    />

                    <SettingsDivider />

                    <StudioSwitch
                      label={t("settings.editor.paramHints")}
                      description={t("settings.editor.paramHintsDesc")}
                      checked={editorParamHints()}
                      onChange={setEditorParamHints}
                    />
                  </Surface>
                </View>
              );
            }

            if (active === "widgets") {
              return (
                <View style={{ gap: 12 }}>
                  <SettingsSectionHeader
                    title={() => t("settings.widgets.heading")}
                    desc={() => t("settings.widgets.desc")}
                  />

                  <Surface variant="inset" style={{ padding: 18, gap: 14 }}>
                    <StudioSwitch
                      label={t("settings.widgets.fileTree")}
                      description={t("settings.widgets.fileTreeDesc")}
                      checked={isFileTreeOpen()}
                      onChange={() => toggleFileTreePanel()}
                    />
                    <SettingsDivider />
                    <StudioSwitch
                      label={t("settings.widgets.editor")}
                      description={t("settings.widgets.editorDesc")}
                      checked={isEditorOpen()}
                      onChange={() => toggleEditorPanel()}
                    />
                    <SettingsDivider />
                    <StudioSwitch
                      label={t("settings.widgets.player")}
                      description={t("settings.widgets.playerDesc")}
                      checked={isPlayerOpen()}
                      onChange={() => togglePlayerPanel()}
                    />
                    <SettingsDivider />
                    <StudioSwitch
                      label={t("settings.widgets.exec")}
                      description={t("settings.widgets.execDesc")}
                      checked={isExecWidgetVisible()}
                      onChange={() => toggleExecWidget()}
                    />
                    <SettingsDivider />
                    <StudioSwitch
                      label={t("settings.widgets.sandbox")}
                      description={t("settings.widgets.sandboxDesc")}
                      checked={isSandboxWidgetVisible()}
                      onChange={() => toggleSandboxWidget()}
                    />
                    <SettingsDivider />
                    <StudioSwitch
                      label={t("settings.widgets.timeline")}
                      description={t("settings.widgets.timelineDesc")}
                      checked={isTimelineVisible()}
                      onChange={() => toggleTimelineDock()}
                    />
                  </Surface>
                </View>
              );
            }

            if (active === "mcp") {
              const snap = studioSnap();
              const tk = studioTokens();
              const configJson = buildMcpClientConfigJson(
                snap.projectRoot,
                snap.mcpPort,
              );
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
                        backgroundColor: tk.surface.high,
                        flexShrink: 0,
                      }}
                    >
                      <View
                        style={{
                          width: 7,
                          height: 7,
                          borderRadius: 4,
                          backgroundColor: snap.mcpRunning
                            ? "#34d399"
                            : tk.text.muted,
                        }}
                      />
                      <Text
                        style={{
                          fontSize: 11,
                          fontWeight: "500",
                          color: snap.mcpRunning
                            ? tk.text.primary
                            : tk.text.muted,
                        }}
                      >
                        {() =>
                          snap.mcpRunning
                            ? t("settings.mcp.statusRunning", {
                                addr: snap.mcpAddr,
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
                      checked={snap.mcpEnabled}
                      onChange={(enabled) => {
                        const err = setMcpBridge(enabled, snap.mcpPort);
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
                          backgroundColor: tk.surface.high,
                          color: tk.text.primary,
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

                    {snap.mcpError || mcpFeedback() ? (
                      <Text
                        style={{
                          fontSize: 11.5,
                          color: snap.mcpError
                            ? tk.status.danger
                            : "#34d399",
                        }}
                      >
                        {snap.mcpError || mcpFeedback()}
                      </Text>
                    ) : null}
                  </Surface>

                  <Surface variant="inset" style={{ padding: 18, gap: 10 }}>
                    <Text
                      style={{
                        fontSize: 13,
                        fontWeight: "600",
                        color: tk.text.primary,
                      }}
                    >
                      {() => t("settings.mcp.configHeading")}
                    </Text>
                    <Text
                      style={{
                        fontSize: 11.5,
                        color: tk.text.muted,
                      }}
                    >
                      {() => t("settings.mcp.configDesc")}
                    </Text>
                    <View
                      style={{
                        padding: 12,
                        borderRadius: STUDIO_RADIUS.md,
                        backgroundColor: tk.surface.base,
                      }}
                    >
                      <Text
                        style={{
                          fontSize: 11.5,
                          color: tk.text.secondary,
                        }}
                      >
                        {configJson}
                      </Text>
                    </View>

                    <SettingsDivider />

                    <Text
                      style={{
                        fontSize: 12,
                        fontWeight: "500",
                        color: tk.text.secondary,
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
                            backgroundColor: tk.surface.high,
                            justifyContent: "center",
                          }}
                        >
                          <Text
                            style={{
                              fontSize: 11,
                              color: tk.text.secondary,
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
                        version: studioSnap().kirVersion,
                        files: studioSnap().files.length,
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
                        lipschitz: studioSnap().lipschitzBound.toFixed(2),
                        events: studioSnap().replayEvents,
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
          }}
        </View>
      </Scroll>
    </Surface>
  );
}
