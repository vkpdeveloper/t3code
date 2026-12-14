import { cubicBezier, Easing, ReduceMotion } from "react-native-reanimated";

/** Panes can open and close together; matching duration and easing prevents the center pane from wobbling. */
export const WORKSPACE_PANE_TIMING = {
  duration: 250,
  easing: Easing.bezier(0.2, 0, 0, 1),
  reduceMotion: ReduceMotion.System,
} as const;

/** The same curve as `WORKSPACE_PANE_TIMING`, for CSS transitions. */
export const WORKSPACE_PANE_CSS_EASING = cubicBezier(0.2, 0, 0, 1);
