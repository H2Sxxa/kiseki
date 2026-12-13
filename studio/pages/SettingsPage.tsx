import { locale, Scroll, signal, Text, View } from "nsh";
import { setLocale, t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import {
  Activity,
  Boxes,
  Globe,
  Monitor,
  Moon,
  Orbit,
  Play,
  RotateCcw,
  Settings,
  SlidersHorizontal,
  Sun,
} from "nsh-icon-lucide";
import {
  isEditorOpen,
  isExecWidgetVisible,
  isFileTreeOpen,
  isPlayerOpen,
  isSandboxWidgetVisible,
  isTimelineVisible,
  navigateTo,
  resetStudioCamera,
  setAutoOrbit,
  setOrbitDistance,
  setPlaybackSpeed,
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
  TimeSlider,
} from "../ui";

type SettingsSection = "general" | "viewport" | "playback" | "widgets" | "kernel";

const SPEED_OPTIONS = [0.25, 0.5, 1.0, 2.0];

/** Two-column Studio Settings page with live Light/Dark theme & `zh-CN`/`en-US` i18n switchers. */
export function SettingsPage() {
  const section = signal<SettingsSection>("general");

  const sectionItems: {
    id: SettingsSection;
    label: () => string;
    icon: string;
  }[] = [
    { id: "general", label: () => t("settings.sec.general"), icon: Globe },
    { id: "viewport", label: () => t("settings.sec.viewport"), icon: Orbit },
    { id: "playback", label: () => t("settings.sec.playback"), icon: Play },
    { id: "widgets", label: () => t("settings.sec.widgets"), icon: Boxes },
    { id: "kernel", label: () => t("settings.sec.kernel"), icon: Activity },
  ];

  const isZh = () => locale().toLowerCase().startsWith("zh");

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
      <Scroll style={{ flex: 1, padding: 24 }}>
        <View style={{ gap: 16, maxWidth: 620 }}>
          {() => {
            const active = section();

            if (active === "general") {
              return (
                <View style={{ gap: 14 }}>
                  <View style={{ gap: 3 }}>
                    <Text
                      style={{
                        fontSize: 16,
                        fontWeight: "600",
                        color: studioTokens().text.primary,
                      }}
                    >
                      {() => t("settings.general.heading")}
                    </Text>
                    <Text
                      style={{
                        fontSize: 12,
                        color: studioTokens().text.secondary,
                      }}
                    >
                      {() => t("settings.general.desc")}
                    </Text>
                  </View>

                  <Surface variant="inset" style={{ padding: 16, gap: 16 }}>
                    {/* Theme Appearance Switcher */}
                    <View
                      style={{
                        flexDirection: "row",
                        justifyContent: "space-between",
                        alignItems: "center",
                      }}
                    >
                      <View style={{ gap: 2 }}>
                        <Text
                          style={{
                            fontSize: 12.5,
                            color: studioTokens().text.primary,
                          }}
                        >
                          {() => t("settings.general.theme")}
                        </Text>
                        <Text
                          style={{
                            fontSize: 11,
                            color: studioTokens().text.muted,
                          }}
                        >
                          {() => t("settings.general.themeDesc")}
                        </Text>
                      </View>
                      <View style={{ flexDirection: "row", gap: 6 }}>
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
                      </View>
                    </View>

                    {/* Language Switcher */}
                    <View
                      style={{
                        flexDirection: "row",
                        justifyContent: "space-between",
                        alignItems: "center",
                      }}
                    >
                      <View style={{ gap: 2 }}>
                        <Text
                          style={{
                            fontSize: 12.5,
                            color: studioTokens().text.primary,
                          }}
                        >
                          {() => t("settings.general.language")}
                        </Text>
                        <Text
                          style={{
                            fontSize: 11,
                            color: studioTokens().text.muted,
                          }}
                        >
                          {() => t("settings.general.languageDesc")}
                        </Text>
                      </View>
                      <View style={{ flexDirection: "row", gap: 6 }}>
                        <StudioButton
                          label="简体中文"
                          variant="chip"
                          size="sm"
                          selected={isZh()}
                          onPress={() => setLocale("zh-CN")}
                        />
                        <StudioButton
                          label="English"
                          variant="chip"
                          size="sm"
                          selected={!isZh()}
                          onPress={() => setLocale("en-US")}
                        />
                      </View>
                    </View>
                  </Surface>
                </View>
              );
            }

            if (active === "viewport") {
              return (
                <View style={{ gap: 14 }}>
                  <View
                    style={{
                      flexDirection: "row",
                      alignItems: "center",
                      justifyContent: "space-between",
                    }}
                  >
                    <View style={{ gap: 3 }}>
                      <Text
                        style={{
                          fontSize: 16,
                          fontWeight: "600",
                          color: studioTokens().text.primary,
                        }}
                      >
                        {() => t("settings.viewport.heading")}
                      </Text>
                      <Text
                        style={{
                          fontSize: 12,
                          color: studioTokens().text.secondary,
                        }}
                      >
                        {() => t("settings.viewport.desc")}
                      </Text>
                    </View>
                    <StudioButton
                      icon={RotateCcw}
                      label={t("settings.viewport.reset")}
                      variant="chip"
                      onPress={resetStudioCamera}
                    />
                  </View>

                  <Surface variant="inset" style={{ padding: 16, gap: 16 }}>
                    <StudioSwitch
                      label={t("settings.viewport.autoOrbit")}
                      description={t("settings.viewport.autoOrbitDesc")}
                      checked={studioSnap().autoOrbit}
                      onChange={setAutoOrbit}
                    />

                    <StudioSwitch
                      label={t("settings.viewport.grid")}
                      description={t("settings.viewport.gridDesc")}
                      checked={studioSnap().showGrid}
                      onChange={setShowGrid}
                    />

                    <View style={{ gap: 6 }}>
                      <View
                        style={{
                          flexDirection: "row",
                          justifyContent: "space-between",
                          alignItems: "center",
                        }}
                      >
                        <Text
                          style={{
                            fontSize: 12.5,
                            color: studioTokens().text.primary,
                          }}
                        >
                          {() => t("settings.viewport.distance")}
                        </Text>
                        <Text
                          style={{
                            fontSize: 12,
                            color: studioTokens().accent.primary,
                          }}
                        >
                          {() => `${studioSnap().orbitDistance.toFixed(1)} m`}
                        </Text>
                      </View>
                      <TimeSlider
                        value={studioSnap().orbitDistance}
                        min={8}
                        max={30}
                        step={0.5}
                        onChange={setOrbitDistance}
                      />
                    </View>
                  </Surface>
                </View>
              );
            }

            if (active === "playback") {
              return (
                <View style={{ gap: 14 }}>
                  <View style={{ gap: 3 }}>
                    <Text
                      style={{
                        fontSize: 16,
                        fontWeight: "600",
                        color: studioTokens().text.primary,
                      }}
                    >
                      {() => t("settings.playback.heading")}
                    </Text>
                    <Text
                      style={{
                        fontSize: 12,
                        color: studioTokens().text.secondary,
                      }}
                    >
                      {() => t("settings.playback.desc")}
                    </Text>
                  </View>

                  <Surface variant="inset" style={{ padding: 16, gap: 12 }}>
                    <View
                      style={{
                        flexDirection: "row",
                        justifyContent: "space-between",
                        alignItems: "center",
                      }}
                    >
                      <View style={{ gap: 2 }}>
                        <Text
                          style={{
                            fontSize: 12.5,
                            color: studioTokens().text.primary,
                          }}
                        >
                          {() => t("settings.playback.speed")}
                        </Text>
                        <Text
                          style={{
                            fontSize: 11,
                            color: studioTokens().text.muted,
                          }}
                        >
                          {() => t("settings.playback.speedDesc")}
                        </Text>
                      </View>
                      <View style={{ flexDirection: "row", gap: 6 }}>
                        {SPEED_OPTIONS.map((spd) => (
                          <StudioButton
                            label={`${spd}×`}
                            variant="chip"
                            size="xs"
                            selected={
                              Math.abs(studioSnap().playbackSpeed - spd) < 0.01
                            }
                            onPress={() => setPlaybackSpeed(spd)}
                          />
                        ))}
                      </View>
                    </View>
                  </Surface>
                </View>
              );
            }

            if (active === "widgets") {
              return (
                <View style={{ gap: 14 }}>
                  <View style={{ gap: 3 }}>
                    <Text
                      style={{
                        fontSize: 16,
                        fontWeight: "600",
                        color: studioTokens().text.primary,
                      }}
                    >
                      {() => t("settings.widgets.heading")}
                    </Text>
                    <Text
                      style={{
                        fontSize: 12,
                        color: studioTokens().text.secondary,
                      }}
                    >
                      {() => t("settings.widgets.desc")}
                    </Text>
                  </View>

                  <Surface variant="inset" style={{ padding: 16, gap: 16 }}>
                    <StudioSwitch
                      label={t("settings.widgets.fileTree")}
                      description={t("settings.widgets.fileTreeDesc")}
                      checked={isFileTreeOpen()}
                      onChange={() => toggleFileTreePanel()}
                    />
                    <StudioSwitch
                      label={t("settings.widgets.editor")}
                      description={t("settings.widgets.editorDesc")}
                      checked={isEditorOpen()}
                      onChange={() => toggleEditorPanel()}
                    />
                    <StudioSwitch
                      label={t("settings.widgets.player")}
                      description={t("settings.widgets.playerDesc")}
                      checked={isPlayerOpen()}
                      onChange={() => togglePlayerPanel()}
                    />
                    <StudioSwitch
                      label={t("settings.widgets.exec")}
                      description={t("settings.widgets.execDesc")}
                      checked={isExecWidgetVisible()}
                      onChange={() => toggleExecWidget()}
                    />
                    <StudioSwitch
                      label={t("settings.widgets.sandbox")}
                      description={t("settings.widgets.sandboxDesc")}
                      checked={isSandboxWidgetVisible()}
                      onChange={() => toggleSandboxWidget()}
                    />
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

            return (
              <View style={{ gap: 14 }}>
                <View style={{ gap: 3 }}>
                  <Text
                    style={{
                      fontSize: 16,
                      fontWeight: "600",
                      color: studioTokens().text.primary,
                    }}
                  >
                    {() => t("settings.kernel.heading")}
                  </Text>
                  <Text
                    style={{
                      fontSize: 12,
                      color: studioTokens().text.secondary,
                    }}
                  >
                    {() => t("settings.kernel.desc")}
                  </Text>
                </View>

                <Surface variant="inset" style={{ padding: 16, gap: 10 }}>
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
                        fontSize: 12.5,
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
