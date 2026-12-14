import type {
  LayoutAnimationConfig,
  MotionPlayOptions,
  MotionSpec,
  ViewStyle,
} from "nsh";

type SpringSpec = NonNullable<MotionPlayOptions["spring"]>;

/**
 * Material 3 Expressive spring physics tokens.
 *
 * - **Spatial springs** carry calibrated slight overshoot for tactile physicality
 *   (position, scale, shape morphing, panel reveals).
 * - **Effects springs** are critically damped with zero overshoot (color, opacity).
 */
export const M3_SPRING = {
  /** Snappy micro-interactions: buttons, chips, switch thumb, icon toggles. */
  fastSpatial: { stiffness: 1400, damping: 60, mass: 1 } as SpringSpec,
  /** Standard spatial motion: popovers, context menus, floating HUD widgets, docks. */
  defaultSpatial: { stiffness: 700, damping: 42, mass: 1 } as SpringSpec,
  /** Relaxed spatial motion: page & settings section reveals. */
  slowSpatial: { stiffness: 360, damping: 30, mass: 1 } as SpringSpec,
  /** Critically damped color/opacity response (no bounce). */
  fastEffects: { stiffness: 3800, damping: 123, mass: 1 } as SpringSpec,
} as const;

/** Native UI-thread CSS-style transition presets aligned with M3 Expressive springs. */
export const M3_TRANSITION = {
  /** Interactive controls: background color, shape morphing (`border-radius`), and press scale. */
  button: {
    transitionProperty: "background-color, border-radius, transform, opacity",
    transitionTimingFunction: "spring(1400, 60, 1)",
  } satisfies Partial<ViewStyle>,
  /** Color & opacity only (critically damped, no overshoot). */
  color: {
    transitionProperty: "background-color, border-color, opacity",
    transitionDuration: 160,
    transitionTimingFunction: "ease-out",
  } satisfies Partial<ViewStyle>,
  /** Structural pills, selection indicators, and surface containers. */
  shape: {
    transitionProperty: "background-color, border-radius, transform, opacity",
    transitionTimingFunction: "spring(700, 42, 1)",
  } satisfies Partial<ViewStyle>,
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
