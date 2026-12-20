import type {
  LayoutAnimationConfig,
  MotionPlayOptions,
  MotionSpec,
} from "nsh";
import { M3 } from "nsh-m3";

type SpringSpec = NonNullable<MotionPlayOptions["spring"]>;

/** Material 3 Expressive spring physics tokens sourced from `nsh-m3`. */
export const M3_SPRING = {
  fastSpatial: M3.motion("fastSpatial") as SpringSpec,
  defaultSpatial: M3.motion("defaultSpatial") as SpringSpec,
  slowSpatial: M3.motion("slowSpatial") as SpringSpec,
  fastEffects: M3.motion("fastEffects") as SpringSpec,
} as const;

/** Reusable `MotionSpec` keyframe presets for `createMotion(...)`. */
export const M3_MOTION = {
  /** Crisp expressive spring drop-in for context menus and in-stage popovers. */
  menuEnter: {
    duration: 220,
    keyframes: {
      opacity: [0, 1],
      scale: [0.92, 1],
      translateY: [-6, 0],
    },
  } satisfies MotionSpec,
  /** Smooth upward spring reveal for the bottom `TimelineDock`. */
  dockEnter: {
    duration: 280,
    keyframes: {
      opacity: [0, 1],
      translateY: [18, 0],
      scale: [0.97, 1],
    },
  } satisfies MotionSpec,
  /** Gentle spring reveal for floating HUD widgets (`ExecutionWidget`, `SandboxWidget`). */
  widgetEnter: {
    duration: 260,
    keyframes: {
      opacity: [0, 1],
      translateY: [-8, 0],
      scale: [0.96, 1],
    },
  } satisfies MotionSpec,
  /** Subtle expressive glide for Settings category switches and page content. */
  sectionEnter: {
    duration: 260,
    keyframes: {
      opacity: [0, 1],
      translateY: [10, 0],
    },
  } satisfies MotionSpec,
} as const;

/** M3 Expressive layout spring config for `LayoutAnimation.configureNext(...)`. */
export const M3_LAYOUT_SPRING: LayoutAnimationConfig = {
  duration: 280,
  create: { type: "spring", springDamping: 0.82, property: "opacity" },
  update: { type: "spring", springDamping: 0.85 },
  delete: { type: "easeOut", property: "opacity" },
};
