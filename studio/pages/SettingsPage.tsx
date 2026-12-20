import { createMotion, platform, Scroll, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button, Card, Divider, Icon, M3, Sidebar, SidebarItem } from "nsh-m3";
import {
  CODE,
  EXPLORE,
  EXTENSION,
  MONITORING,
  PUBLIC,
  SETTINGS,
} from "nsh-m3/icons/outlined";
import { navigateTo } from "../store/studioStore";
import { M3_MOTION, M3_SPRING } from "../ui";
import { EditorSettingsSection } from "./settings/EditorSettingsSection";
import { GeneralSettingsSection } from "./settings/GeneralSettingsSection";
import { KernelSettingsSection } from "./settings/KernelSettingsSection";
import { McpSettingsSection } from "./settings/McpSettingsSection";

type SettingsSection = "general" | "editor" | "mcp" | "kernel";

/** Two-column Studio Settings page with Theme, Viewport, Editor, Widgets, MCP Server & Kernel diagnostics. */
export function SettingsPage() {
  const section = signal<SettingsSection>("general");
  const contentMotion = createMotion({
    enter: M3_MOTION.sectionEnter,
    spring: M3_SPRING.defaultSpatial,
  });

  function selectSection(next: SettingsSection) {
    if (section() === next) return;
    section.set(next);
    contentMotion.play(M3_MOTION.sectionEnter, {
      spring: M3_SPRING.defaultSpatial,
    });
  }

  const sectionItems: {
    id: SettingsSection;
    label: () => string;
    icon: string;
  }[] = [
    { id: "general", label: () => t("settings.sec.general"), icon: PUBLIC },
    { id: "editor", label: () => t("settings.sec.editor"), icon: CODE },
    ...(platform.os === "web"
      ? []
      : [{ id: "mcp" as const, label: () => t("settings.sec.mcp"), icon: EXTENSION }]),
    { id: "kernel", label: () => t("settings.sec.kernel"), icon: MONITORING },
  ];

  return (
    <Card
      variant="filled"
      containerColor="surfaceContainerLow"
      shape="large"
      elevation={0}
      style={{
        flex: 1,
        flexDirection: "row",
        overflow: "hidden",
      }}
    >
      {/* Left Column: Settings Categories (matches Sidebar's native 256px width) */}
      <View style={{ width: 256, flexShrink: 0, flexDirection: "column" }}>
        <Sidebar
          containerColor="surfaceContainerLow"
          style={{ flex: 1, width: 256 }}
          header={
            <View
              style={{
                flexDirection: "row",
                alignItems: "center",
                gap: 10,
                paddingHorizontal: 14,
                paddingTop: 10,
                paddingBottom: 4,
              }}
            >
              <Icon
                source={SETTINGS}
                size={20}
                class="text-m3-primary"
              />
              <Text
                class="text-m3-on-surface"
                style={{ ...M3.typography("titleMedium"), fontWeight: "600" }}
              >
                {() => t("settings.title")}
              </Text>
            </View>
          }
        >
          {sectionItems.map((item) => (
            <SidebarItem
              label={item.label()}
              icon={<Icon source={item.icon} size={19} />}
              selected={section() === item.id}
              onPress={() => selectSection(item.id)}
            />
          ))}
        </Sidebar>

        <View style={{ paddingHorizontal: 14, paddingBottom: 14, gap: 12 }}>
          <Divider />
          <Button
            leadingIcon={<Icon source={EXPLORE} size={18} />}
            label={t("settings.back")}
            variant="tonal"
            size="small"
            onPress={() => navigateTo("studio")}
          />
        </View>
      </View>

      {/* Right Column: Elevated content sheet with centered editorial rhythm */}
      <Card
        variant="filled"
        containerColor="surfaceContainerLowest"
        shape="large"
        elevation={0}
        style={{
          flex: 1,
          minWidth: 0,
          overflow: "hidden",
          margin: 10,
          marginLeft: 0,
        }}
      >
        <Scroll
          style={{ flex: 1 }}
          contentStyle={{
            alignItems: "center",
            paddingHorizontal: 36,
            paddingVertical: 32,
          }}
        >
          <View
            style={{
              gap: 28,
              maxWidth: 760,
              width: "100%",
              ...contentMotion.style,
            }}
          >
            {() => {
              switch (section()) {
                case "general":
                  return <GeneralSettingsSection />;
                case "editor":
                  return <EditorSettingsSection />;
                case "mcp":
                  return <McpSettingsSection />;
                case "kernel":
                default:
                  return <KernelSettingsSection />;
              }
            }}
          </View>
        </Scroll>
      </Card>
    </Card>
  );
}
