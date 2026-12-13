import { Slider } from "nsh/base";
import { STUDIO_RADIUS, studioTokens } from "./theme";

export interface TimeSliderProps {
  value: number;
  min?: number;
  max: number;
  step?: number;
  onChange: (nextTime: number) => void;
}

/** Styled deterministic timeline scrubber wrapping `nsh/base` `Slider`. */
export function TimeSlider(props: TimeSliderProps) {
  return (
    <Slider
      value={props.value}
      min={props.min ?? 0}
      max={props.max}
      step={props.step ?? 0.02}
      accessibilityLabel="Simulation timeline scrubber"
      trackStyle={{ height: 20, justifyContent: "center" }}
      indicatorStyle={{
        height: 6,
        borderRadius: STUDIO_RADIUS.pill,
        backgroundColor: studioTokens().surface.highest,
      }}
      rangeStyle={{
        borderRadius: STUDIO_RADIUS.pill,
        backgroundColor: studioTokens().accent.primary,
      }}
      thumbStyle={{
        width: 14,
        height: 14,
        borderRadius: 7,
        backgroundColor: studioTokens().accent.primary,
      }}
      onChange={({ value }) => {
        const t = typeof value === "number" ? value : value[0];
        props.onChange(t);
      }}
    />
  );
}
