import type { MotionSpec } from "nsh";

/** Reusable app-level `MotionSpec` keyframe presets for `createMotion(...)`.
 *  Pair with `M3.motion(token)` / `M3.layoutSpring(token)` / `M3.sharedSpring(token)` from `nsh-m3`. */
export const M3_MOTION = {
  /** Expressive spring emerge from top-right anchor for context menus and in-stage popovers. */
  menuEnter: {
    duration: 240,
    keyframes: {
      opacity: [0, 1],
      scale: [0.93, 1],
      translateX: [6, 0],
      translateY: [-10, 0],
    },
  } satisfies MotionSpec,
  /** Crisp critically-damped exit tucking a popover back toward its top-right anchor. */
  menuExit: {
    duration: 150,
    keyframes: {
      opacity: [1, 0],
      scale: [1, 0.94],
      translateX: [0, 6],
      translateY: [0, -8],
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
  /** Subtle expressive glide for Settings/Docs category switches and page content. */
  sectionEnter: {
    duration: 260,
    keyframes: {
      opacity: [0, 1],
      translateY: [10, 0],
    },
  } satisfies MotionSpec,
  /** M3 Fade-Through + gentle glide for top-level route transitions (Welcome / Studio / Docs / Settings). */
  pageEnter: {
    duration: 240,
    keyframes: {
      opacity: [0, 1],
      translateY: [10, 0],
      scale: [0.988, 1],
    },
  } satisfies MotionSpec,
} as const;
