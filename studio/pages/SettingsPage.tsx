import { createMotion, effect, platform, Scroll, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import {
  Activity,
  Boxes,
  FileCode,
  Globe,
  Orbit,
  Plug,
  Settings,
} from "nsh-icon-lucide";
import { navigateTo } from "../store/studioStore";
import {
  iconClass,
  M3_MOTION,
  M3_SPRING,
  M3_TRANSITION,
  STUDIO_RADIUS,
  StudioButton,
  studioTokens,
  Surface,
} from "../ui";
import { EditorSettingsSection } from "./settings/EditorSettingsSection";
import { GeneralSettingsSection } from "./settings/GeneralSettingsSection";
import { KernelSettingsSection } from "./settings/KernelSettingsSection";
import { McpSettingsSection } from "./settings/McpSettingsSection";
import { WidgetsSettingsSection } from "./settings/WidgetsSettingsSection";

type SettingsSection = "general" | "editor" | "widgets" | "mcp" | "kernel";

/** Two-column Studio Settings page with Theme, Viewport, Editor, Widgets, MCP Server & Kernel diagnostics. */
export function SettingsPage() {
  const section = signal<SettingsSection>("general");
  const contentMotion = createMotion({
    enter: M3_MOTION.sectionEnter,
    spring: M3_SPRING.defaultSpatial,
  });

  let initialized = false;
  effect(() => {
    section();
    if (!initialized) {
      initialized = true;
      return;
    }
    contentMotion.play(M3_MOTION.sectionEnter, {
      spring: M3_SPRING.defaultSpatial,
    });
  });

  const sectionItems: {
    id: SettingsSection;
    label: () => string;
    icon: string;
  }[] = [
    { id: "general", label: () => t("settings.sec.general"), icon: Globe },
    { id: "editor", label: () => t("settings.sec.editor"), icon: FileCode },
    { id: "widgets", label: () => t("settings.sec.widgets"), icon: Boxes },
    ...(platform.os === "web"
      ? []
      : [{ id: "mcp" as const, label: () => t("settings.sec.mcp"), icon: Plug }]),
    { id: "kernel", label: () => t("settings.sec.kernel"), icon: Activity },
  ];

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
            class="active:scale-95"
            style={{
              height: 34,
              paddingLeft: 10,
              paddingRight: 10,
              borderRadius:
                section() === item.id ? STUDIO_RADIUS.pill : STUDIO_RADIUS.md,
              flexDirection: "row",
              alignItems: "center",
              gap: 9,
              backgroundColor:
                section() === item.id
                  ? studioTokens().accent.primaryContainer
                  : "transparent",
              ...M3_TRANSITION.button,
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
        <View
          style={{
            gap: 22,
            maxWidth: 740,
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
              case "widgets":
                return <WidgetsSettingsSection />;
              case "mcp":
                return <McpSettingsSection />;
              case "kernel":
              default:
                return <KernelSettingsSection />;
            }
          }}
        </View>
      </Scroll>
    </Surface>
  );
}
