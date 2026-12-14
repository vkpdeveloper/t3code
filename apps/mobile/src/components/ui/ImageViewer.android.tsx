import { Image } from "expo-image";
import { useGT } from "gt-react-native";
import { useState, type ReactNode } from "react";
import { Modal, StyleSheet, View } from "react-native";
import {
  GestureDetector,
  GestureHandlerRootView,
  useCompetingGestures,
  useExclusiveGestures,
  usePanGesture,
  usePinchGesture,
  useSimultaneousGestures,
  useTapGesture,
} from "react-native-gesture-handler";
import Animated, {
  cancelAnimation,
  Easing,
  ReduceMotion,
  useAnimatedStyle,
  useSharedValue,
  withDecay,
  withSpring,
  withTiming,
  type SharedValue,
} from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";

import {
  clampZoom,
  containSize,
  FIT,
  zoomAtFocal,
  zoomBounds,
  type Size,
  type Zoom,
} from "../../lib/imageZoom";
import { nativeSvgPreviewUri } from "../../lib/svgDataUrl";
import { AppActivityIndicator } from "./AppActivityIndicator";

const MAX_ZOOM = 5;
const DOUBLE_TAP_ZOOM = 2.5;
// Pages lay out this many times larger and scale down, so zoomed images stay sharp. expo-image
// decodes to the laid-out size, capped at the image's own size and Android's bitmap limit.
const RESOLUTION = 3;
const FLICK_VELOCITY = 500;
const SETTLE = {
  duration: 250,
  easing: Easing.out(Easing.cubic),
  reduceMotion: ReduceMotion.System,
};
const SPRING_BACK = { dampingRatio: 1, duration: 300, reduceMotion: ReduceMotion.System };
const FADE = { duration: 150, reduceMotion: ReduceMotion.System };

/** idle until a pan activates; then it pans a zoomed image, pages, or drags to dismiss. */
type PanMode = "idle" | "pan" | "page" | "dismiss";

export interface ImageViewerImage {
  readonly uri?: string;
  readonly name?: string;
}

interface Motion {
  /** The strip's offset in pages; the settled page is `Math.round(position)`. */
  readonly position: SharedValue<number>;
  readonly scale: SharedValue<number>;
  readonly x: SharedValue<number>;
  readonly y: SharedValue<number>;
  readonly dismissY: SharedValue<number>;
  readonly naturalSizes: SharedValue<Readonly<Record<number, Size>>>;
}

function shouldDismiss(translation: number, velocity: number, height: number) {
  "worklet";
  if (Math.abs(velocity) > 800) return Math.sign(velocity) === Math.sign(translation);
  return Math.abs(translation) > height * 0.15;
}

/** 1 at rest, fading to 0 as a dismiss drag reaches half the screen. */
function dismissOpacity(dismissY: number, height: number) {
  "worklet";
  return height > 0 ? 1 - Math.min(Math.abs(dismissY) / (height / 2), 1) : 1;
}

/**
 * Full-screen image gallery. Zoom, paging and swipe-to-dismiss run on the UI thread, so they
 * stay smooth while JavaScript is busy. Back, the header and a swipe up or down close it.
 */
export function ImageViewer(props: {
  readonly images: readonly ImageViewerImage[];
  readonly initialIndex: number;
  readonly onRequestClose: () => void;
  readonly renderHeader: (index: number) => ReactNode;
}) {
  const gt = useGT();
  const { images, onRequestClose } = props;
  const last = images.length - 1;
  const [page, setPage] = useState(props.initialIndex);
  const [chromeVisible, setChromeVisible] = useState(true);
  const frame = useSharedValue<Size>({ width: 0, height: 0 });
  const position = useSharedValue(props.initialIndex);
  const scale = useSharedValue(1);
  const x = useSharedValue(0);
  const y = useSharedValue(0);
  const dismissY = useSharedValue(0);
  const naturalSizes = useSharedValue<Readonly<Record<number, Size>>>({});
  const motion: Motion = { position, scale, x, y, dismissY, naturalSizes };
  const closing = useSharedValue(false);
  const mode = useSharedValue<PanMode>("idle");
  const pinching = useSharedValue(false);
  const pinchStart = useSharedValue({ zoom: FIT, focalX: 0, focalY: 0, scale: 1, pointers: 0 });
  const panStart = useSharedValue({
    zoom: FIT,
    position: 0,
    dismissY: 0,
    translationX: 0,
    translationY: 0,
    pointers: 0,
  });

  const toggleChrome = () => setChromeVisible((visible) => !visible);
  // The settled page's image size at fit; the whole frame until the image loads.
  const fitted = () => {
    "worklet";
    const natural = naturalSizes.get()[Math.round(position.get())];
    return natural ? containSize(natural, frame.get()) : frame.get();
  };
  const currentZoom = (): Zoom => {
    "worklet";
    return { scale: scale.get(), x: x.get(), y: y.get() };
  };
  const stopZoom = () => {
    "worklet";
    cancelAnimation(scale);
    cancelAnimation(x);
    cancelAnimation(y);
  };
  const animateZoom = (target: Zoom) => {
    "worklet";
    scale.set(withTiming(target.scale, SETTLE));
    x.set(withTiming(target.x, SETTLE));
    y.set(withTiming(target.y, SETTLE));
  };

  // Focal points arrive in the frame's coordinates; zoom translation is about its center.
  const pinch = usePinchGesture({
    onActivate: (event) => {
      if (closing.get() || mode.get() === "page" || mode.get() === "dismiss") return;
      const { width, height } = frame.get();
      stopZoom();
      pinching.set(true);
      pinchStart.set({
        zoom: currentZoom(),
        focalX: event.focalX - width / 2,
        focalY: event.focalY - height / 2,
        scale: event.scale,
        pointers: event.numberOfPointers,
      });
    },
    onUpdate: (event) => {
      if (!pinching.get()) return;
      const { width, height } = frame.get();
      const start = pinchStart.get();
      const focal = { x: event.focalX - width / 2, y: event.focalY - height / 2 };
      if (event.numberOfPointers !== start.pointers) {
        // A lifted or added finger jumps the focal point; continue from here instead.
        pinchStart.set({
          zoom: currentZoom(),
          focalX: focal.x,
          focalY: focal.y,
          scale: event.scale,
          pointers: event.numberOfPointers,
        });
        return;
      }
      const nextScale = Math.min(
        Math.max((start.zoom.scale * event.scale) / start.scale, 1),
        MAX_ZOOM,
      );
      const next = clampZoom(
        zoomAtFocal(start.zoom, { x: start.focalX, y: start.focalY }, focal, nextScale),
        frame.get(),
        MAX_ZOOM,
        fitted(),
      );
      scale.set(next.scale);
      x.set(next.x);
      y.set(next.y);
    },
    onFinalize: () => {
      if (!pinching.get()) return;
      pinching.set(false);
      scheduleOnRN(setChromeVisible, scale.get() <= 1);
    },
  });

  const pan = usePanGesture({
    onBegin: () => {
      // A touch catches a flung image, like a scroll view.
      stopZoom();
    },
    onActivate: (event) => {
      let next: PanMode = "dismiss";
      if (closing.get()) next = "idle";
      // Two fingers are a pinch, never a page swipe or a dismiss.
      else if (pinching.get() || event.numberOfPointers > 1 || scale.get() > 1) next = "pan";
      else if (Math.abs(event.translationX) > Math.abs(event.translationY)) next = "page";
      if (next === "page") cancelAnimation(position);
      if (next === "dismiss") cancelAnimation(dismissY);
      mode.set(next);
      panStart.set({
        zoom: currentZoom(),
        position: position.get(),
        dismissY: dismissY.get(),
        translationX: event.translationX,
        translationY: event.translationY,
        pointers: event.numberOfPointers,
      });
    },
    onUpdate: (event) => {
      const start = panStart.get();
      const current = mode.get();
      if (current === "page") {
        const next = start.position - (event.translationX - start.translationX) / frame.get().width;
        // Resist past the first and last image.
        position.set(next < 0 ? next / 3 : next > last ? last + (next - last) / 3 : next);
      } else if (current === "dismiss") {
        dismissY.set(start.dismissY + event.translationY - start.translationY);
      } else if (current === "pan") {
        if (pinching.get() || event.numberOfPointers !== start.pointers) {
          // The pinch owns the transform, and a finger change jumps the translation; resume from here.
          panStart.set({
            ...start,
            zoom: currentZoom(),
            translationX: event.translationX,
            translationY: event.translationY,
            pointers: event.numberOfPointers,
          });
          return;
        }
        const next = clampZoom(
          {
            scale: scale.get(),
            x: start.zoom.x + event.translationX - start.translationX,
            y: start.zoom.y + event.translationY - start.translationY,
          },
          frame.get(),
          MAX_ZOOM,
          fitted(),
        );
        x.set(next.x);
        y.set(next.y);
      }
    },
    onDeactivate: (event) => {
      const current = mode.get();
      if (current === "page") {
        const at = position.get();
        let target = Math.round(at);
        if (!event.canceled && Math.abs(event.velocityX) > FLICK_VELOCITY) {
          target = event.velocityX < 0 ? Math.floor(at) + 1 : Math.ceil(at) - 1;
        }
        target = Math.min(Math.max(target, 0), last);
        position.set(withTiming(target, SETTLE));
        scheduleOnRN(setPage, target);
      } else if (current === "dismiss") {
        const offset = dismissY.get();
        const { height } = frame.get();
        if (!event.canceled && shouldDismiss(offset, event.velocityY, height)) {
          closing.set(true);
          dismissY.set(
            withTiming(Math.sign(offset) * height, SETTLE, (finished) => {
              if (finished) scheduleOnRN(onRequestClose);
            }),
          );
        } else {
          dismissY.set(withSpring(0, SPRING_BACK));
        }
      } else if (current === "pan" && !pinching.get()) {
        const { maxX, maxY } = zoomBounds(scale.get(), frame.get(), fitted());
        const reduceMotion = ReduceMotion.System;
        x.set(withDecay({ velocity: event.velocityX, clamp: [-maxX, maxX], reduceMotion }));
        y.set(withDecay({ velocity: event.velocityY, clamp: [-maxY, maxY], reduceMotion }));
      }
    },
    onFinalize: () => {
      mode.set("idle");
    },
  });

  const doubleTap = useTapGesture({
    numberOfTaps: 2,
    onActivate: (event) => {
      if (closing.get()) return;
      stopZoom();
      if (scale.get() > 1) {
        animateZoom(FIT);
        scheduleOnRN(setChromeVisible, true);
        return;
      }
      const { width, height } = frame.get();
      const tap = { x: event.x - width / 2, y: event.y - height / 2 };
      const zoomed = zoomAtFocal(currentZoom(), tap, tap, DOUBLE_TAP_ZOOM);
      animateZoom(clampZoom(zoomed, frame.get(), MAX_ZOOM, fitted()));
      scheduleOnRN(setChromeVisible, false);
    },
  });
  const singleTap = useTapGesture({
    onActivate: () => {
      if (!closing.get()) scheduleOnRN(toggleChrome);
    },
  });
  const gesture = useCompetingGestures(
    useSimultaneousGestures(pinch, pan),
    useExclusiveGestures(doubleTap, singleTap),
  );

  const stripStyle = useAnimatedStyle(() => ({
    transform: [{ translateX: -position.get() * frame.get().width }],
  }));
  const backdropStyle = useAnimatedStyle(() => ({
    opacity: dismissOpacity(dismissY.get(), frame.get().height),
  }));
  const headerDismissStyle = useAnimatedStyle(() => ({
    opacity: dismissOpacity(dismissY.get(), frame.get().height),
  }));
  const chromeStyle = useAnimatedStyle(() => ({
    opacity: withTiming(chromeVisible ? 1 : 0, FADE),
  }));

  // TalkBack swipes navigate, so it pages through these actions instead.
  const goToPage = (target: number) => {
    stopZoom();
    scale.set(1);
    x.set(0);
    y.set(0);
    position.set(withTiming(target, SETTLE));
    setPage(target);
  };

  return (
    <Modal
      visible
      transparent
      animationType="fade"
      statusBarTranslucent
      navigationBarTranslucent
      onRequestClose={onRequestClose}
    >
      <GestureHandlerRootView style={styles.fill}>
        <Animated.View className="absolute inset-0 bg-black" style={backdropStyle} />
        <GestureDetector gesture={gesture}>
          <View
            collapsable={false}
            style={styles.fill}
            onLayout={(event) => {
              const { width, height } = event.nativeEvent.layout;
              const previous = frame.get();
              if (previous.width === width && previous.height === height) return;
              frame.set({ width, height });
              // The old offsets no longer fit the new frame, so a resize starts over at fit.
              stopZoom();
              scale.set(1);
              x.set(0);
              y.set(0);
            }}
            accessible
            accessibilityRole={last > 0 ? "adjustable" : "image"}
            accessibilityLabel={images[page]?.name ?? gt`Image`}
            {...(last > 0
              ? {
                  accessibilityActions: [{ name: "increment" }, { name: "decrement" }],
                  onAccessibilityAction: ({ nativeEvent }) => {
                    const step = nativeEvent.actionName === "increment" ? 1 : -1;
                    const target = Math.min(Math.max(page + step, 0), last);
                    if (target !== page) goToPage(target);
                  },
                }
              : {})}
          >
            <Animated.View style={[styles.fill, stripStyle]}>
              {images.map((image, index) =>
                Math.abs(index - page) <= 1 ? (
                  <ViewerPage
                    key={image.uri ?? `pending:${index}`}
                    image={image}
                    index={index}
                    motion={motion}
                  />
                ) : null,
              )}
            </Animated.View>
          </View>
        </GestureDetector>
        <Animated.View
          className="absolute inset-x-0 top-0"
          style={headerDismissStyle}
          pointerEvents={chromeVisible ? "box-none" : "none"}
          importantForAccessibility={chromeVisible ? "auto" : "no-hide-descendants"}
        >
          <Animated.View style={chromeStyle}>{props.renderHeader(page)}</Animated.View>
        </Animated.View>
      </GestureHandlerRootView>
    </Modal>
  );
}

function ViewerPage(props: {
  readonly image: ImageViewerImage;
  readonly index: number;
  readonly motion: Motion;
}) {
  const { index, motion } = props;
  const [status, setStatus] = useState<"loading" | "loaded" | "failed">("loading");
  // Every rendered page reads the zoom, but only the settled one applies it.
  const zoomStyle = useAnimatedStyle(() => {
    const active = Math.round(motion.position.get()) === index;
    return {
      transform: [
        { translateX: active ? motion.x.get() : 0 },
        { translateY: active ? motion.y.get() + motion.dismissY.get() : 0 },
        { scale: (active ? motion.scale.get() : 1) / RESOLUTION },
      ],
    };
  });
  const { uri } = props.image;
  return (
    <View
      className="absolute inset-y-0 w-full items-center justify-center"
      style={{ left: `${index * 100}%` }}
    >
      <Animated.View style={[styles.resolution, zoomStyle]}>
        {uri ? (
          <Image
            source={{ uri: nativeSvgPreviewUri(uri) }}
            contentFit="contain"
            style={styles.fill}
            onLoad={(event) => {
              const { width, height } = event.source;
              if (width > 0 && height > 0) {
                motion.naturalSizes.modify((sizes) => {
                  "worklet";
                  return { ...sizes, [index]: { width, height } };
                });
              }
              setStatus("loaded");
            }}
            onError={() => setStatus("failed")}
          />
        ) : null}
      </Animated.View>
      {status === "loading" ? (
        <View pointerEvents="none" className="absolute inset-0 items-center justify-center">
          <AppActivityIndicator color="#ffffff" />
        </View>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  resolution: { width: `${RESOLUTION * 100}%`, height: `${RESOLUTION * 100}%` },
});
