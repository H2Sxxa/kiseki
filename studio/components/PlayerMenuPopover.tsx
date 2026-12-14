import { createMotion, Scroll, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import {
  ChevronLeft,
  ChevronRight,
  Globe,
  History,
  Menu,
  Play,
  X,
} from "nsh-icon-lucide";
import {
  activeWorldName,
  isExecWidgetVisible,
  isSandboxWidgetVisible,
  isTimelineVisible,
  jumpToTime,
  openActiveWorldFile,
  replayMarkers,
  toggleExecWidget,
  toggleSandboxWidget,
  toggleTimelineDock,
} from "../store/studioStore";
import {
  iconClass,
  M3_MOTION,
  M3_SPRING,
  M3_TRANSITION,
  STUDIO_RADIUS,
  studioTokens,
  StudioButton,
  StudioSwitch,
  Surface,
} from "../ui";

type MenuView = "menu" | "replay";

/**
 * Top-right player hamburger menu rendered as an in-stage floating card (no OS popup HWND,
 * avoiding Windows DWM/MPO monitor flicker over the wgpu `GpuView` swapchain).
 */
export function PlayerMenuPopover() {
  const open = signal(false);
  const view = signal<MenuView>("menu");

  const closeMenu = () => {
    open.set(false);
    view.set("menu");
  };

  const toggleMenu = () => {
    if (open()) {
      closeMenu();
    } else {
      open.set(true);
    }
  };

  return (
    <View style={{ alignItems: "flex-end", gap: 8 }}>
      {/* Top-right hamburger trigger button */}
      <Surface
        variant="float"
        style={{
          width: 32,
          height: 32,
          borderRadius: open() ? STUDIO_RADIUS.pill : STUDIO_RADIUS.md,
          alignItems: "center",
          justifyContent: "center",
          ...M3_TRANSITION.button,
        }}
      >
        <View
          onPress={toggleMenu}
          class="active:scale-90"
          style={{
            width: 32,
            height: 32,
            alignItems: "center",
            justifyContent: "center",
            ...M3_TRANSITION.button,
          }}
        >
          <Icon
            icon={open() ? X : Menu}
            size={16}
            strokeWidth={1.9}
            label={t("playerMenu.title")}
            class={iconClass(open() ? "primary" : "ink")}
          />
        </View>
      </Surface>

      {/* In-stage floating menu / ReplayLog panel */}
      {() => {
        if (!open()) return null;
        const tk = studioTokens();

        if (view() === "replay") {
          const replayMotion = createMotion({
            enter: M3_MOTION.menuEnter,
            spring: M3_SPRING.fastSpatial,
          });
          return (
            <Surface
              variant="panel"
              style={{
                width: 324,
                padding: 14,
                gap: 10,
                borderRadius: STUDIO_RADIUS.lg,
                ...replayMotion.style,
              }}
            >
              {/* ReplayLog Header */}
              <View
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 8,
                }}
              >
                <View
                  onPress={() => view.set("menu")}
                  style={{
                    flexDirection: "row",
                    alignItems: "center",
                    gap: 4,
                    paddingRight: 4,
                  }}
                >
                  <Icon
                    icon={ChevronLeft}
                    size={15}
                    strokeWidth={2}
                    class={iconClass("secondary")}
                  />
                  <Icon
                    icon={History}
                    size={14}
                    strokeWidth={1.8}
                    class={iconClass("primary")}
                  />
                  <Text
                    style={{
                      fontSize: 13,
                      fontWeight: "600",
                      color: tk.text.primary,
                    }}
                  >
                    {() => t("replay.title")}
                  </Text>
                </View>

                <StudioButton
                  icon={Globe}
                  label={t("replay.editWorld")}
                  variant="tonal"
                  size="xs"
                  onPress={() => {
                    openActiveWorldFile();
                    closeMenu();
                  }}
                />
              </View>

              <Text style={{ fontSize: 11, color: tk.text.muted }}>
                {() =>
                  t("replay.compactSubtitle", {
                    world: activeWorldName() || "empty",
                    count: replayMarkers().length,
                  })
                }
              </Text>

              <View
                style={{
                  height: 1,
                  backgroundColor: tk.surface.high,
                }}
              />

              {() => {
                const markers = replayMarkers();
                if (markers.length === 0) {
                  return (
                    <View
                      style={{
                        padding: 12,
                        borderRadius: STUDIO_RADIUS.md,
                        backgroundColor: tk.surface.inset,
                      }}
                    >
                      <Text style={{ fontSize: 11.5, color: tk.text.muted }}>
                        {() => t("replay.empty")}
                      </Text>
                    </View>
                  );
                }
                return (
                  <Scroll style={{ maxHeight: 300 }}>
                    <View style={{ gap: 5 }}>
                      {markers.map((ev, idx) => (
                        <View
                          onPress={() => jumpToTime(ev.t)}
                          style={{
                            flexDirection: "row",
                            alignItems: "center",
                            justifyContent: "space-between",
                            gap: 10,
                            paddingTop: 7,
                            paddingBottom: 7,
                            paddingLeft: 10,
                            paddingRight: 8,
                            borderRadius: STUDIO_RADIUS.md,
                            backgroundColor: tk.surface.inset,
                          }}
                        >
                          <View
                            style={{
                              flex: 1,
                              minWidth: 0,
                              flexDirection: "row",
                              alignItems: "center",
                              gap: 8,
                            }}
                          >
                            <View
                              style={{
                                width: 6,
                                height: 6,
                                borderRadius: 3,
                                backgroundColor: tk.accent.primary,
                                flexShrink: 0,
                              }}
                            />
                            <View style={{ flex: 1, minWidth: 0, gap: 1 }}>
                              <Text
                                style={{
                                  fontSize: 12,
                                  fontWeight: "500",
                                  color: tk.text.primary,
                                }}
                              >
                                {`#${idx + 1} · ${ev.kind}`}
                              </Text>
                              <Text
                                style={{
                                  fontSize: 10.5,
                                  color: tk.text.muted,
                                }}
                              >
                                {`t = ${ev.t.toFixed(3)}s`}
                              </Text>
                            </View>
                          </View>

                          <Icon
                            icon={Play}
                            size={12}
                            strokeWidth={2}
                            class={iconClass("primary")}
                          />
                        </View>
                      ))}
                    </View>
                  </Scroll>
                );
              }}
            </Surface>
          );
        }

        const menuMotion = createMotion({
          enter: M3_MOTION.menuEnter,
          spring: M3_SPRING.fastSpatial,
        });
        return (
          <Surface
            variant="panel"
            style={{
              width: 324,
              padding: 14,
              gap: 12,
              borderRadius: STUDIO_RADIUS.lg,
              ...menuMotion.style,
            }}
          >
            <Text
              style={{
                fontSize: 11.5,
                fontWeight: "600",
                color: tk.text.secondary,
              }}
            >
              {() => t("playerMenu.overlays")}
            </Text>

            <View style={{ gap: 12 }}>
              <StudioSwitch
                label={t("playerMenu.exec")}
                description={t("playerMenu.execDesc")}
                checked={isExecWidgetVisible()}
                onChange={() => toggleExecWidget()}
              />
              <StudioSwitch
                label={t("playerMenu.sandbox")}
                description={t("playerMenu.sandboxDesc")}
                checked={isSandboxWidgetVisible()}
                onChange={() => toggleSandboxWidget()}
              />
              <StudioSwitch
                label={t("playerMenu.timeline")}
                description={t("playerMenu.timelineDesc")}
                checked={isTimelineVisible()}
                onChange={() => toggleTimelineDock()}
              />
            </View>

            <View
              style={{
                height: 1,
                backgroundColor: tk.surface.high,
              }}
            />

            <View
              onPress={() => view.set("replay")}
              style={{
                flexDirection: "row",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 10,
                paddingTop: 8,
                paddingBottom: 8,
                paddingLeft: 10,
                paddingRight: 8,
                borderRadius: STUDIO_RADIUS.md,
                backgroundColor: tk.surface.high,
              }}
            >
              <View
                style={{
                  flex: 1,
                  minWidth: 0,
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 8,
                }}
              >
                <Icon
                  icon={History}
                  size={15}
                  strokeWidth={1.8}
                  class={iconClass("primary")}
                />
                <Text
                  style={{
                    fontSize: 12.5,
                    fontWeight: "500",
                    color: tk.text.primary,
                  }}
                >
                  {() => t("replay.title")}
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
                <View
                  style={{
                    paddingLeft: 7,
                    paddingRight: 7,
                    height: 19,
                    borderRadius: STUDIO_RADIUS.pill,
                    backgroundColor: tk.accent.primaryContainer,
                    justifyContent: "center",
                  }}
                >
                  <Text
                    style={{
                      fontSize: 10.5,
                      fontWeight: "600",
                      color: tk.accent.onPrimaryContainer,
                    }}
                  >
                    {() => `${replayMarkers().length}`}
                  </Text>
                </View>
                <Icon
                  icon={ChevronRight}
                  size={14}
                  strokeWidth={2}
                  class={iconClass("secondary")}
                />
              </View>
            </View>
          </Surface>
        );
      }}
    </View>
  );
}
