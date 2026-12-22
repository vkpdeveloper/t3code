import { type ReactNode, useLayoutEffect, useRef } from "react";
import { AnimationCurve, View, type ViewProps, type ViewRef } from "nitro-ui-renderer";

import { isReduceMotionEnabled } from "./uikit.ts";

/** A one-shot entrance, in seconds and points. It starts from these values and ends at rest. */
export interface EnterMotion {
  readonly duration: number;
  readonly delay?: number;
  readonly translateY?: number;
  readonly scale?: number;
  /** Where the scale grows from, as fractions of the view; its center by default. */
  readonly originX?: number;
  readonly originY?: number;
}

function rest(view: ViewRef) {
  view.opacity = 1;
  view.setTranslation(0, 0, 0);
  view.setScale(1, 1, 1);
}

/**
 * Plays `motion` once each time `motionKey` changes to a row that has one. Nothing animates out,
 * and a recycled cell that shows another row lands at rest.
 */
export function EnterView(
  props: Omit<ViewProps, "ref"> & {
    readonly motion: EnterMotion | null;
    readonly motionKey: string;
    readonly children?: ReactNode;
  },
) {
  const { motion, motionKey, ...viewProps } = props;
  const viewRef = useRef<ViewRef | null>(null);
  const motionRef = useRef(motion);
  useLayoutEffect(() => {
    motionRef.current = motion;
  });
  useLayoutEffect(() => {
    const view = viewRef.current;
    const entering = motionRef.current;
    if (view === null) return;
    if (entering === null || isReduceMotionEnabled()) {
      rest(view);
      return;
    }
    // Hidden until its first layout, which the scale's origin needs.
    view.opacity = 0;
    let stop: (() => void) | undefined;
    const frame = requestAnimationFrame(() => {
      const scale = entering.scale ?? 1;
      const { width, height } = view.getFrame();
      view.setScale(scale, scale, 1);
      view.setTranslation(
        ((entering.originX ?? 0.5) - 0.5) * (1 - scale) * width,
        (entering.translateY ?? 0) + ((entering.originY ?? 0.5) - 0.5) * (1 - scale) * height,
        0,
      );
      const animator = view.animate(entering.duration, AnimationCurve.EaseOut, () => rest(view));
      animator.startAnimation(entering.delay ?? 0);
      stop = () => animator.stopAnimation();
    });
    return () => {
      cancelAnimationFrame(frame);
      stop?.();
      rest(view);
    };
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- plays once per row, not when its motion object changes
  }, [motionKey]);
  return <View {...viewProps} ref={viewRef} />;
}
