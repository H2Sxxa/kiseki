import { createMotion, Text, View } from "nsh";
import { t } from "nsh/i18n";
import {
  ChevronDown,
  Pause,
  Play,
  StepBack,
  StepForward,
} from "nsh-icon-lucide";
import {
  isPlaying,
  jumpToTime,
  playbackSpeed,
  replayMarkers,
  scrubToTime,
  setPlaybackSpeed,
  simTime,
  spellDuration,
  stepSimTime,
  togglePlaying,
  toggleTimelineDock,
} from "../store/studioStore";
import {
  IconButton,
  M3_MOTION,
  M3_SPRING,
  STUDIO_RADIUS,
  studioTokens,
  StudioButton,
  Surface,
  TimeSlider,
} from "../ui";

export interface TimelineDockProps {
  /** Compact mode when the 3D stage is narrow. */
  compact?: () => boolean;
}

const SPEED_STEPS = [0.25, 0.5, 1.0, 2.0];

/** Center-bottom floating deterministic `f64` timeline transport & ReplayLog event jumper. */
export function TimelineDock(props: TimelineDockProps) {
  const isCompact = () => props.compact?.() ?? false;
  const dockMotion = createMotion({
    enter: M3_MOTION.dockEnter,
    spring: M3_SPRING.defaultSpatial,
  });
  const cycleSpeed = () => {
    const cur = playbackSpeed();
    const idx = SPEED_STEPS.findIndex((s) => Math.abs(s - cur) < 0.05);
    const next = SPEED_STEPS[(idx + 1) % SPEED_STEPS.length];
    setPlaybackSpeed(next);
  };

  return (
    <Surface
      variant="float"
      style={{
        position: "absolute",
        left: 14,
        right: 14,
        bottom: 14,
        borderRadius: STUDIO_RADIUS.xl,
        paddingTop: 10,
        paddingBottom: 10,
        paddingLeft: 12,
        paddingRight: 12,
        gap: 8,
        ...dockMotion.style,
      }}
    >
      <View
        style={{
          flexDirection: "row",
          flexWrap: "wrap",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 6,
        }}
      >
        <View style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
          <IconButton
            icon={isPlaying() ? Pause : Play}
            label={isPlaying() ? t("timeline.pause") : t("timeline.play")}
            variant="primary"
            onPress={togglePlaying}
          />
          <IconButton
            icon={StepBack}
            label={t("timeline.stepBack")}
            onPress={() => stepSimTime(-0.2)}
          />
          <IconButton
            icon={StepForward}
            label={t("timeline.stepForward")}
            onPress={() => stepSimTime(0.2)}
          />
          <Text
            style={{
              fontSize: 12,
              color: studioTokens().text.primary,
              marginLeft: 4,
            }}
          >
            {() =>
              `t = ${simTime().toFixed(3)}s / ${spellDuration().toFixed(1)}s`
            }
          </Text>
          <StudioButton
            label={`${playbackSpeed()}×`}
            variant="chip"
            size="xs"
            selected={Math.abs(playbackSpeed() - 1.0) > 0.01}
            onPress={cycleSpeed}
          />
        </View>

        <View
          style={{
            flexDirection: "row",
            flexWrap: "wrap",
            alignItems: "center",
            gap: 6,
          }}
        >
          {() =>
            replayMarkers()
              .slice(isCompact() ? -1 : -3)
              .map((m) => (
                <StudioButton
                  label={`${m.kind} @ ${m.t.toFixed(1)}s`}
                  variant="chip"
                  size="xs"
                  onPress={() => jumpToTime(m.t)}
                />
              ))
          }
          {() =>
            isCompact() ? null : (
              <Text style={{ fontSize: 11, color: studioTokens().text.muted }}>
                {() => t("timeline.deterministic")}
              </Text>
            )
          }
          <IconButton
            icon={ChevronDown}
            label={t("timeline.hide")}
            onPress={toggleTimelineDock}
          />
        </View>
      </View>

      <TimeSlider
        value={simTime()}
        max={spellDuration()}
        onChange={scrubToTime}
      />
    </Surface>
  );
}
