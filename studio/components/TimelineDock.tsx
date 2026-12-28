import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button, Card, Icon, IconButton, M3, Slider, Tooltip } from "nsh-m3";
import {
  EXPAND_MORE,
  PAUSE,
  PLAY_ARROW,
  SKIP_NEXT,
  SKIP_PREVIOUS,
} from "nsh-m3/icons/outlined";
import {
  isPlaying,
  playbackSpeed,
  scrubToTime,
  setPlaybackSpeed,
  simTime,
  spellDuration,
  stepSimTime,
  togglePlaying,
  toggleTimelineDock,
} from "../store/studioStore";

export interface TimelineDockProps {
  /** Compact mode when the 3D stage is narrow. */
  compact?: () => boolean;
}

const SPEED_STEPS = [0.25, 0.5, 1.0, 2.0];

/** Clean single-row floating playback transport bar with M3E wavy scrubber and Container Transform morph. */
export function TimelineDock(props: TimelineDockProps) {
  const isCompact = () => props.compact?.() ?? false;
  const cycleSpeed = () => {
    const cur = playbackSpeed();
    const idx = SPEED_STEPS.findIndex((s) => Math.abs(s - cur) < 0.05);
    const next = SPEED_STEPS[(idx + 1) % SPEED_STEPS.length];
    setPlaybackSpeed(next);
  };

  return (
    <View
      sharedBounds="timeline-dock"
      sharedResize="clip"
      sharedTransition={M3.sharedSpring("defaultSpatial")}
      style={{
        position: "absolute",
        left: 14,
        right: 14,
        bottom: 14,
        borderRadius: 999,
      }}
    >
      <Card
        variant="elevated"
        containerColor="surfaceContainerHigh"
        shape="full"
        elevation="level3"
        style={{
          flexDirection: "row",
          alignItems: "center",
          paddingHorizontal: 10,
          paddingVertical: 6,
          gap: 6,
        }}
      >
      {/* Left: Transport controls */}
      <View style={{ flexDirection: "row", alignItems: "center", gap: 2, flexShrink: 0 }}>
        <Tooltip text={isPlaying() ? t("timeline.pause") : t("timeline.play")} placement="top">
          <IconButton
            accessibilityLabel={isPlaying() ? t("timeline.pause") : t("timeline.play")}
            variant="filled"
            size={34}
            shape={isPlaying() ? "square" : "round"}
            onPress={togglePlaying}
          >
            <Icon source={isPlaying() ? PAUSE : PLAY_ARROW} size={18} />
          </IconButton>
        </Tooltip>
        {() =>
          isCompact() ? null : (
            <>
              <Tooltip text={t("timeline.stepBack")} placement="top">
                <IconButton
                  accessibilityLabel={t("timeline.stepBack")}
                  variant="text"
                  size={30}
                  onPress={() => stepSimTime(-0.2)}
                >
                  <Icon source={SKIP_PREVIOUS} size={18} />
                </IconButton>
              </Tooltip>
              <Tooltip text={t("timeline.stepForward")} placement="top">
                <IconButton
                  accessibilityLabel={t("timeline.stepForward")}
                  variant="text"
                  size={30}
                  onPress={() => stepSimTime(0.2)}
                >
                  <Icon source={SKIP_NEXT} size={18} />
                </IconButton>
              </Tooltip>
            </>
          )
        }
      </View>

      {/* Center: M3E wavy playback scrubber */}
      <View style={{ flex: 1, minWidth: 80, paddingHorizontal: 4 }}>
        <Slider
          value={simTime()}
          min={0}
          max={spellDuration()}
          step={0.02}
          size="extraSmall"
          wavy
          playing={isPlaying()}
          valueIndicator={false}
          accessibilityLabel="Simulation timeline scrubber"
          onChange={({ value }) => {
            const next = typeof value === "number" ? value : value[0];
            scrubToTime(next);
          }}
        />
      </View>

      {/* Right: Time readout, speed toggle & hide */}
      <View style={{ flexDirection: "row", alignItems: "center", gap: 4, flexShrink: 0 }}>
        <Text
          class="text-m3-on-surface-variant"
          style={{
            fontSize: 11.5,
            fontFamily: "monospace",
            paddingHorizontal: 4,
          }}
        >
          {() =>
            isCompact()
              ? `${simTime().toFixed(1)}s`
              : `${simTime().toFixed(2)}s / ${spellDuration().toFixed(1)}s`
          }
        </Text>
        <Button
          label={`${playbackSpeed()}×`}
          variant={Math.abs(playbackSpeed() - 1.0) > 0.01 ? "tonal" : "text"}
          size={28}
          onPress={cycleSpeed}
        />
        <Tooltip text={t("timeline.hide")} placement="top">
          <IconButton
            accessibilityLabel={t("timeline.hide")}
            variant="text"
            size={28}
            onPress={toggleTimelineDock}
          >
            <Icon source={EXPAND_MORE} size={18} />
          </IconButton>
        </Tooltip>
      </View>
      </Card>
    </View>
  );
}
