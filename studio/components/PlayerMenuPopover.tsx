import { createMotion, Scroll, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import {
  Badge,
  Button,
  Card,
  Divider,
  Icon,
  IconButton,
  List,
  ListItem,
  Tooltip,
} from "nsh-m3";
import {
  BOLT,
  CATEGORY,
  CHEVRON_LEFT,
  CHEVRON_RIGHT,
  CLOSE,
  HISTORY,
  MENU,
  MY_LOCATION,
  NEAR_ME,
  PLAY_ARROW,
  PUBLIC,
  RADAR,
  SCHEDULE,
  SWAP_HORIZ,
  TURN_SHARP_RIGHT,
  VIEW_IN_AR,
} from "nsh-m3/icons/outlined";
import {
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
import { M3_MOTION, M3_SPRING, StudioSwitch } from "../ui";

type MenuView = "menu" | "replay";

interface GroupedReplayEntry {
  t: number;
  kind: string;
  count: number;
}

function replayEventDisplay(kind: string): { label: string; icon: string } {
  switch (kind) {
    case "Unit::Kill":
      return { label: t("replay.kind.unitKill"), icon: CLOSE };
    case "Unit::TimerTransition":
      return { label: t("replay.kind.timerTransition"), icon: SCHEDULE };
    case "Unit::ProximityTransition":
      return { label: t("replay.kind.proximityTransition"), icon: RADAR };
    case "Unit::WallReflect":
      return { label: t("replay.kind.wallReflect"), icon: TURN_SHARP_RIGHT };
    case "Unit::Homing":
      return { label: t("replay.kind.homing"), icon: NEAR_ME };
    case "Unit::ScriptTransition":
      return { label: t("replay.kind.scriptTransition"), icon: SWAP_HORIZ };
    case "Unit::HostTransition":
      return { label: t("replay.kind.hostTransition"), icon: SWAP_HORIZ };
    case "Env::Voxels":
      return { label: t("replay.kind.envVoxels"), icon: VIEW_IN_AR };
    case "Env::Solids":
      return { label: t("replay.kind.envSolids"), icon: CATEGORY };
    case "Entity::Snapshot":
      return { label: t("replay.kind.entitySnapshot"), icon: MY_LOCATION };
    default:
      return { label: kind, icon: BOLT };
  }
}

function groupReplayMarkers(markers: { t: number; kind: string }[]): GroupedReplayEntry[] {
  const groups: GroupedReplayEntry[] = [];
  for (const ev of markers) {
    const prev = groups[groups.length - 1];
    if (prev && prev.kind === ev.kind && Math.abs(prev.t - ev.t) < 1e-4) {
      prev.count += 1;
    } else {
      groups.push({ t: ev.t, kind: ev.kind, count: 1 });
    }
  }
  return groups;
}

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
      <Tooltip text={t("playerMenu.title")} placement="left">
        <IconButton
          accessibilityLabel={t("playerMenu.title")}
          variant={open() ? "filled" : "elevated"}
          size={38}
          shape={open() ? "round" : "square"}
          onPress={toggleMenu}
        >
          <Icon source={open() ? CLOSE : MENU} size={19} />
        </IconButton>
      </Tooltip>

      {/* In-stage floating menu / ReplayLog panel */}
      {() => {
        if (!open()) return null;

        if (view() === "replay") {
          const replayMotion = createMotion({
            enter: M3_MOTION.menuEnter,
            spring: M3_SPRING.fastSpatial,
          });
          return (
            <Card
              variant="elevated"
              containerColor="surfaceContainer"
              shape="extraLarge"
              elevation="level3"
              style={{
                width: 276,
                maxWidth: "100%",
                padding: 14,
                gap: 10,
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
                    source={CHEVRON_LEFT}
                    size={18}
                    class="text-m3-on-surface-variant"
                  />
                  <Icon
                    source={HISTORY}
                    size={16}
                    class="text-m3-primary"
                  />
                  <Text
                    class="text-m3-on-surface"
                    style={{ fontSize: 13, fontWeight: "600" }}
                  >
                    {() => t("replay.title")}
                  </Text>
                </View>

                <Button
                  leadingIcon={<Icon source={PUBLIC} size={15} />}
                  label={t("replay.editWorld")}
                  variant="tonal"
                  size={24}
                  onPress={() => {
                    openActiveWorldFile();
                    closeMenu();
                  }}
                />
              </View>

              <Divider />

              {() => {
                const markers = replayMarkers();
                if (markers.length === 0) {
                  return (
                    <Card
                      variant="filled"
                      containerColor="surfaceContainerLow"
                      shape="medium"
                      elevation={0}
                      style={{ padding: 12 }}
                    >
                      <Text
                        class="text-m3-on-surface-variant"
                        style={{ fontSize: 11.5 }}
                      >
                        {() => t("replay.empty")}
                      </Text>
                    </Card>
                  );
                }
                const grouped = groupReplayMarkers(markers);
                return (
                  <Scroll style={{ maxHeight: 300 }}>
                    <List variant="segmented">
                      {grouped.map((ev) => {
                        const info = replayEventDisplay(ev.kind);
                        const title = ev.count > 1 ? `${info.label} ×${ev.count}` : info.label;
                        return (
                          <ListItem
                            leading={
                              <Icon
                                source={info.icon}
                                size={17}
                                class="text-m3-primary"
                              />
                            }
                            headline={title}
                            supportingText={`t = ${ev.t.toFixed(2)}s`}
                            trailing={
                              <Icon
                                source={PLAY_ARROW}
                                size={16}
                                class="text-m3-on-surface-variant"
                              />
                            }
                            onPress={() => jumpToTime(ev.t)}
                          />
                        );
                      })}
                    </List>
                  </Scroll>
                );
              }}
            </Card>
          );
        }

        const menuMotion = createMotion({
          enter: M3_MOTION.menuEnter,
          spring: M3_SPRING.fastSpatial,
        });
        return (
          <Card
            variant="elevated"
            containerColor="surfaceContainer"
            shape="extraLarge"
            elevation="level3"
            style={{
              width: 276,
              maxWidth: "100%",
              padding: 14,
              gap: 10,
              ...menuMotion.style,
            }}
          >
            <Text
              class="text-m3-on-surface-variant"
              style={{ fontSize: 11.5, fontWeight: "600" }}
            >
              {() => t("playerMenu.overlays")}
            </Text>

            <View style={{ gap: 10 }}>
              <StudioSwitch
                label={t("playerMenu.exec")}
                checked={isExecWidgetVisible()}
                onChange={() => toggleExecWidget()}
              />
              <StudioSwitch
                label={t("playerMenu.sandbox")}
                checked={isSandboxWidgetVisible()}
                onChange={() => toggleSandboxWidget()}
              />
              <StudioSwitch
                label={t("playerMenu.timeline")}
                checked={isTimelineVisible()}
                onChange={() => toggleTimelineDock()}
              />
            </View>

            <Divider />

            <List variant="segmented">
              <ListItem
                headline={t("replay.title")}
                leading={
                  <Icon
                    source={HISTORY}
                    size={18}
                    class="text-m3-primary"
                  />
                }
                trailing={
                  <View
                    style={{
                      flexDirection: "row",
                      alignItems: "center",
                      gap: 6,
                    }}
                  >
                    <Badge
                      count={replayMarkers().length}
                      containerColor="primaryContainer"
                      contentColor="onPrimaryContainer"
                      inline
                    />
                    <Icon
                      source={CHEVRON_RIGHT}
                      size={17}
                      class="text-m3-on-surface-variant"
                    />
                  </View>
                }
                onPress={() => view.set("replay")}
              />
            </List>
          </Card>
        );
      }}
    </View>
  );
}
