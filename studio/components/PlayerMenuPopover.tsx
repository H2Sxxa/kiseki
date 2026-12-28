import {
  createMotion,
  LayoutAnimation,
  platform,
  Scroll,
  signal,
  Text,
  View,
} from "nsh";
import { t } from "nsh/i18n";
import {
  Badge,
  Button,
  ButtonGroup,
  ButtonGroupItem,
  Card,
  Divider,
  Icon,
  IconButton,
  LinearProgressIndicator,
  List,
  ListItem,
  M3,
  TextField,
  Tooltip,
} from "nsh-m3";
import {
  BOLT,
  CATEGORY,
  CHECK,
  CHEVRON_LEFT,
  CHEVRON_RIGHT,
  CLOSE,
  DOWNLOAD,
  HISTORY,
  MENU,
  MY_LOCATION,
  NEAR_ME,
  PLAY_ARROW,
  PUBLIC,
  RADAR,
  REFRESH,
  SCHEDULE,
  SWAP_HORIZ,
  TURN_SHARP_RIGHT,
  VIEW_IN_AR,
} from "nsh-m3/icons/outlined";
import {
  activeDmkIndex,
  autoOrbitEnabled,
  cancelVideoExport,
  type ExportCameraMotion,
  type ExportCameraPreset,
  type ExportFormat,
  exportStatus,
  isExecWidgetVisible,
  isSandboxWidgetVisible,
  isTimelineVisible,
  jumpToTime,
  openActiveWorldFile,
  pickExportDestination,
  refreshExportStatus,
  replayMarkers,
  spellDuration,
  startVideoExport,
  toggleExecWidget,
  toggleSandboxWidget,
  toggleTimelineDock,
  workspaceFiles,
} from "../store/studioStore";
import { M3_MOTION, StudioSwitch, studioTokens } from "../ui";

type MenuView = "menu" | "replay" | "export";

const RES_PRESETS = [
  { label: "720p", width: 1280, height: 720 },
  { label: "1080p", width: 1920, height: 1080 },
  { label: "1440p", width: 2560, height: 1440 },
  { label: "4K", width: 3840, height: 2160 },
] as const;

const FORMAT_OPTIONS: { id: ExportFormat; label: string }[] = [
  { id: "mp4", label: "MP4" },
  { id: "webm", label: "WebM" },
  { id: "gif", label: "GIF" },
  { id: "png_seq", label: "PNG Seq" },
];

const ORBIT_SPEEDS = [12, 18, 30] as const;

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
  const mounted = signal(false);
  const view = signal<MenuView>("menu");
  const popoverMotion = createMotion();
  const exportFormat = signal<ExportFormat>("mp4");
  const resIndex = signal(1); // 1080p default
  const exportFps = signal<30 | 60>(60);
  const camPreset = signal<ExportCameraPreset>("current");
  const camMotion = signal<ExportCameraMotion>("static");
  const orbitDeg = signal<number>(18);
  const ffmpegPath = signal("");

  const setMenuView = (next: MenuView) => {
    LayoutAnimation.configureNext(M3.layoutSpring("defaultSpatial"));
    view.set(next);
  };

  const openMenu = () => {
    LayoutAnimation.configureNext(M3.layoutSpring("defaultSpatial"));
    open.set(true);
    mounted.set(true);
    void popoverMotion.play(M3_MOTION.menuEnter, {
      spring: M3.motion("defaultSpatial"),
    });
  };

  const closeMenu = () => {
    if (!open()) return;
    open.set(false);
    void popoverMotion
      .play(M3_MOTION.menuExit, { spring: M3.motion("fastEffects") })
      .then(({ finished }) => {
        if (finished && !open()) {
          LayoutAnimation.configureNext(M3.layoutSpring("defaultSpatial"));
          mounted.set(false);
          view.set("menu");
        }
      });
  };

  const openExportView = () => {
    camMotion.set(autoOrbitEnabled() ? "orbit" : "static");
    const st = refreshExportStatus(true, ffmpegPath());
    if (!st.ffmpegAvailable && exportFormat() !== "png_seq") {
      exportFormat.set("png_seq");
    }
    setMenuView("export");
  };

  const beginExport = () => {
    const fmt = exportFormat();
    const res = RES_PRESETS[resIndex()];
    const activeDmk = workspaceFiles()[activeDmkIndex()];
    const stem = activeDmk
      ? activeDmk.name.replace(/\.[^.]+$/, "")
      : "kiseki_spell";
    const dest = pickExportDestination(fmt, stem);
    if (!dest) return;
    startVideoExport({
      outputPath: dest,
      width: res.width,
      height: res.height,
      fps: exportFps(),
      format: fmt,
      cameraPreset: camPreset(),
      cameraMotion: camMotion(),
      orbitDegPerSec: orbitDeg(),
      startTime: 0,
      endTime: Math.max(spellDuration(), 0.5),
      ffmpegPath: ffmpegPath().trim(),
    });
  };

  const toggleMenu = () => {
    if (open()) {
      closeMenu();
    } else {
      openMenu();
    }
  };

  return (
    <View style={{ alignItems: "flex-end", gap: 8 }}>
      {/* Top-right hamburger trigger button */}
      <Tooltip text={t("playerMenu.title")} placement="left">
        <IconButton
          accessibilityLabel={t("playerMenu.title")}
          variant={open() ? "filled" : "elevated"}
          size={42}
          shape={open() ? "round" : "square"}
          onPress={toggleMenu}
        >
          <Icon source={open() ? CLOSE : MENU} size={20} />
        </IconButton>
      </Tooltip>

      {/* In-stage floating menu / ReplayLog / Export panel with enter/exit motion & sub-view Container Transform */}
      {() =>
        mounted() ? (
          <View
            style={{
              pointerEvents: open() ? "auto" : "none",
              ...popoverMotion.style,
            }}
          >
            {() => {
              if (view() === "replay") {
                return (
                  <View
                    sharedBounds="player-menu-card"
                    sharedResize="clip"
                    sharedTransition={M3.sharedSpring("defaultSpatial")}
                    style={{ borderRadius: 28 }}
                  >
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
                  onPress={() => setMenuView("menu")}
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
                  </View>
                );
              }

              if (view() === "export") {
                return (
                  <View
                    sharedBounds="player-menu-card"
                    sharedResize="clip"
                    sharedTransition={M3.sharedSpring("defaultSpatial")}
                    style={{ borderRadius: 28 }}
                  >
                    <Card
                      variant="elevated"
                      containerColor="surfaceContainer"
                      shape="extraLarge"
                      elevation="level3"
                      style={{
                        width: 312,
                        maxWidth: "100%",
                        padding: 14,
                        gap: 10,
                      }}
                    >
              {/* Export Header */}
              <View
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 8,
                }}
              >
                <View
                  onPress={() => setMenuView("menu")}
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
                  <Icon source={DOWNLOAD} size={16} class="text-m3-primary" />
                  <Text
                    class="text-m3-on-surface"
                    style={{ fontSize: 13, fontWeight: "600" }}
                  >
                    {() => t("export.title")}
                  </Text>
                </View>

                <IconButton
                  accessibilityLabel="Probe FFmpeg"
                  variant="text"
                  size={26}
                  onPress={() => refreshExportStatus(true, ffmpegPath())}
                >
                  <Icon source={REFRESH} size={15} />
                </IconButton>
              </View>

              <Divider />

              {() => {
                const st = exportStatus();
                const res = RES_PRESETS[resIndex()];
                const dur = Math.max(spellDuration(), 0.5);
                const estFrames = Math.max(1, Math.ceil(dur * exportFps()));
                const pct =
                  st.totalFrames > 0
                    ? Math.min(100, Math.round((st.currentFrame / st.totalFrames) * 100))
                    : 0;

                return (
                  <View style={{ gap: 10 }}>
                    {/* FFmpeg status pill */}
                    <View
                      style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: 6,
                        paddingLeft: 8,
                        paddingRight: 8,
                        paddingTop: 5,
                        paddingBottom: 5,
                        borderRadius: 8,
                        backgroundColor: studioTokens().surface.dim,
                      }}
                    >
                      <Icon
                        source={st.ffmpegAvailable ? CHECK : CLOSE}
                        size={14}
                        color={st.ffmpegAvailable ? "primary" : "error"}
                      />
                      <Text
                        class="text-m3-on-surface-variant"
                        style={{ fontSize: 11, flex: 1 }}
                      >
                        {st.ffmpegAvailable
                          ? t("export.ffmpegReady")
                          : t("export.ffmpegMissing")}
                      </Text>
                    </View>

                    {!st.ffmpegAvailable ? (
                      <TextField
                        variant="filled"
                        size={32}
                        value={ffmpegPath()}
                        placeholder={t("export.ffmpegPathPlaceholder")}
                        onChange={({ value }) => ffmpegPath.set(value)}
                        onSubmit={() => refreshExportStatus(true, ffmpegPath())}
                      />
                    ) : null}

                    {/* Format */}
                    <View style={{ gap: 4 }}>
                      <Text
                        class="text-m3-on-surface-variant"
                        style={{ fontSize: 11, fontWeight: "600" }}
                      >
                        {t("export.format")}
                      </Text>
                      <ButtonGroup variant="connected" size="extraSmall" style={{ width: "100%" }}>
                        {FORMAT_OPTIONS.map((opt) => (
                          <ButtonGroupItem
                            label={opt.label}
                            selected={exportFormat() === opt.id}
                            disabled={st.running || (!st.ffmpegAvailable && opt.id !== "png_seq")}
                            onPress={() => exportFormat.set(opt.id)}
                            style={{ flex: 1 }}
                          />
                        ))}
                      </ButtonGroup>
                    </View>

                    {/* Resolution */}
                    <View style={{ gap: 4 }}>
                      <Text
                        class="text-m3-on-surface-variant"
                        style={{ fontSize: 11, fontWeight: "600" }}
                      >
                        {`${t("export.resolution")} · ${res.width}×${res.height}`}
                      </Text>
                      <ButtonGroup variant="connected" size="extraSmall" style={{ width: "100%" }}>
                        {RES_PRESETS.map((p, idx) => (
                          <ButtonGroupItem
                            label={p.label}
                            selected={resIndex() === idx}
                            disabled={st.running}
                            onPress={() => resIndex.set(idx)}
                            style={{ flex: 1 }}
                          />
                        ))}
                      </ButtonGroup>
                    </View>

                    {/* FPS + Camera Motion */}
                    <View style={{ flexDirection: "row", gap: 8 }}>
                      <View style={{ flex: 1, gap: 4 }}>
                        <Text
                          class="text-m3-on-surface-variant"
                          style={{ fontSize: 11, fontWeight: "600" }}
                        >
                          {t("export.fps")}
                        </Text>
                        <ButtonGroup variant="connected" size="extraSmall" style={{ width: "100%" }}>
                          {([30, 60] as const).map((f) => (
                            <ButtonGroupItem
                              label={`${f}`}
                              selected={exportFps() === f}
                              disabled={st.running}
                              onPress={() => exportFps.set(f)}
                              style={{ flex: 1 }}
                            />
                          ))}
                        </ButtonGroup>
                      </View>

                      <View style={{ flex: 1, gap: 4 }}>
                        <Text
                          class="text-m3-on-surface-variant"
                          style={{ fontSize: 11, fontWeight: "600" }}
                        >
                          {t("export.cameraMotion")}
                        </Text>
                        <ButtonGroup variant="connected" size="extraSmall" style={{ width: "100%" }}>
                          <ButtonGroupItem
                            label={t("export.motionStatic")}
                            selected={camMotion() === "static"}
                            disabled={st.running}
                            onPress={() => camMotion.set("static")}
                            style={{ flex: 1 }}
                          />
                          <ButtonGroupItem
                            label={t("export.motionOrbit")}
                            selected={camMotion() === "orbit"}
                            disabled={st.running}
                            onPress={() => camMotion.set("orbit")}
                            style={{ flex: 1 }}
                          />
                        </ButtonGroup>
                      </View>
                    </View>

                    {camMotion() === "orbit" ? (
                      <ButtonGroup variant="connected" size="extraSmall" style={{ width: "100%" }}>
                        {ORBIT_SPEEDS.map((spd) => (
                          <ButtonGroupItem
                            label={`${spd}°/s`}
                            selected={orbitDeg() === spd}
                            disabled={st.running}
                            onPress={() => orbitDeg.set(spd)}
                            style={{ flex: 1 }}
                          />
                        ))}
                      </ButtonGroup>
                    ) : null}

                    {/* Camera Preset */}
                    <View style={{ gap: 4 }}>
                      <Text
                        class="text-m3-on-surface-variant"
                        style={{ fontSize: 11, fontWeight: "600" }}
                      >
                        {t("export.cameraPreset")}
                      </Text>
                      <ButtonGroup variant="connected" size="extraSmall" style={{ width: "100%" }}>
                        {(
                          [
                            ["current", t("export.cameraCurrent")],
                            ["top", t("export.cameraTop")],
                            ["persp", t("export.cameraPersp")],
                            ["side", t("export.cameraSide")],
                          ] as const
                        ).map(([id, label]) => (
                          <ButtonGroupItem
                            label={label}
                            selected={camPreset() === id}
                            disabled={st.running}
                            onPress={() => camPreset.set(id)}
                            style={{ flex: 1 }}
                          />
                        ))}
                      </ButtonGroup>
                    </View>

                    {/* Progress or Start Button */}
                    {st.running ? (
                      <View style={{ gap: 6 }}>
                        <Text
                          class="text-m3-on-surface"
                          style={{ fontSize: 11.5, fontWeight: "500" }}
                        >
                          {`${t("export.rendering")} ${st.currentFrame} / ${st.totalFrames} (${pct}%)`}
                        </Text>
                        <LinearProgressIndicator
                          value={pct / 100}
                          thickness={6}
                        />
                        <Button
                          label={t("export.cancelButton")}
                          variant="tonal"
                          size={32}
                          onPress={cancelVideoExport}
                        />
                      </View>
                    ) : (
                      <View style={{ gap: 4 }}>
                        <Text
                          class="text-m3-on-surface-variant"
                          style={{ fontSize: 11 }}
                        >
                          {`0.0s – ${dur.toFixed(1)}s · ${estFrames} frames`}
                        </Text>
                        <Button
                          leadingIcon={<Icon source={DOWNLOAD} size={16} />}
                          label={t("export.startButton")}
                          variant="filled"
                          size={34}
                          onPress={beginExport}
                        />
                      </View>
                    )}
                  </View>
                );
              }}
                    </Card>
                  </View>
                );
              }

              return (
                <View
                  sharedBounds="player-menu-card"
                  sharedResize="clip"
                  sharedTransition={M3.sharedSpring("defaultSpatial")}
                  style={{ borderRadius: 28 }}
                >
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
                onPress={() => setMenuView("replay")}
              />
              {platform.os !== "web" ? (
                <ListItem
                  headline={t("export.title")}
                  supportingText={t("export.subtitle")}
                  leading={
                    <Icon
                      source={DOWNLOAD}
                      size={18}
                      class="text-m3-primary"
                    />
                  }
                  trailing={
                    <Icon
                      source={CHEVRON_RIGHT}
                      size={17}
                      class="text-m3-on-surface-variant"
                    />
                  }
                  onPress={openExportView}
                />
              ) : null}
            </List>
                  </Card>
                </View>
              );
            }}
          </View>
        ) : null
      }
    </View>
  );
}
