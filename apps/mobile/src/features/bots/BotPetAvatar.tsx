import { BOT_PET_MOVING_STATES, BOT_PET_ONE_SHOT_STATES } from "@t3tools/client-runtime/bots";
import {
  BOT_PET_COLUMNS,
  BOT_PET_FRAMES_PER_STATE,
  botPetStateLoop,
  locateBotPetState,
} from "@t3tools/contracts";
import { Image } from "expo-image";
import { useEffect } from "react";
import { View } from "react-native";
import Animated, { useAnimatedStyle, useSharedValue } from "react-native-reanimated";

import { useReduceMotionEnabled } from "../../lib/appState";
import { currentPetTick, PET_FRAME_MS, petTick, retainPetTicker } from "./petTicker";
import type { BotPetSprite } from "./petSprites";

type PetPlayback = "still" | "loop" | "once";

/** Where `state` is drawn, falling back to idle for a state the pet lacks or a sheet still loading. */
function petStateFrame(pet: BotPetSprite, state: string) {
  const found = locateBotPetState(pet.base, pet.overlay ?? undefined, state);
  const sheet = found?.sheet === "overlay" ? pet.overlay : pet.base;
  if (found !== null && sheet?.source != null) return { ...found, sheet, source: sheet.source };
  const idle = locateBotPetState(pet.base, undefined, "idle");
  return idle === null || pet.base.source === null
    ? null
    : { ...idle, sheet: pet.base, source: pet.base.source };
}

/**
 * One cell of a pet's sheet in a `size` square, placed by the pet's fit. A busy state or `loop`
 * plays its frames forward and back (straight round for a true cycle), a moment like "happy"
 * plays once, anything else holds still. `motion="still"` holds every pet still; `replayKey`
 * replays a one-shot.
 */
export function BotPetAvatar(props: {
  readonly pet: BotPetSprite;
  readonly state: string;
  readonly size: number;
  readonly motion?: "auto" | "still";
  readonly loop?: boolean;
  /** Plays the state's frames once, whatever the state. */
  readonly once?: boolean;
  readonly replayKey?: number;
}) {
  const reduceMotion = useReduceMotionEnabled();
  const frame = petStateFrame(props.pet, props.state);
  const playback: PetPlayback =
    props.motion === "still" || reduceMotion || frame === null
      ? "still"
      : props.once === true
        ? "once"
        : props.loop === true || BOT_PET_MOVING_STATES.has(props.state)
          ? "loop"
          : BOT_PET_ONE_SHOT_STATES.has(props.state)
            ? "once"
            : "still";
  const startTick = useSharedValue(0);
  const playing = useSharedValue<PetPlayback>("still");
  // A new state, or a replay, starts the frames over. Null while the pet holds still.
  const playKey = playback === "still" ? null : `${props.state}\u0000${props.replayKey ?? 0}`;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- holds the shared pet clock while this pet plays, and lets a one-shot go after its frames
  useEffect(() => {
    playing.set(playback);
    if (playKey === null) return;
    startTick.set(currentPetTick());
    const release = retainPetTicker();
    if (playback === "loop") return release;
    const done = setTimeout(release, PET_FRAME_MS * (BOT_PET_FRAMES_PER_STATE + 1));
    return () => {
      clearTimeout(done);
      release();
    };
  }, [playKey, playback, playing, startTick]);

  const size = props.size;
  const fit = props.pet.fit;
  // Whole points for the drawn cell keep every frame edge on a pixel boundary.
  const cell = Math.round(size * fit.cell);
  const column = frame?.column ?? 0;
  const row = frame?.row ?? 0;
  // 0 1 2 3 2 1 for a motion that ends away from where it starts; 0 1 2 3 for a true cycle.
  const loopLength =
    botPetStateLoop(props.pet.id, props.state) === "cycle"
      ? BOT_PET_FRAMES_PER_STATE
      : 2 * BOT_PET_FRAMES_PER_STATE - 2;
  const animatedStyle = useAnimatedStyle(() => {
    const elapsed = petTick.get() - startTick.get();
    const mode = playing.get();
    const looped = ((elapsed % loopLength) + loopLength) % loopLength;
    const step =
      mode === "loop"
        ? looped < BOT_PET_FRAMES_PER_STATE
          ? looped
          : loopLength - looped
        : mode === "once" && elapsed >= 0 && elapsed < BOT_PET_FRAMES_PER_STATE
          ? elapsed
          : 0;
    return {
      transform: [{ translateX: -(column + step) * cell }, { translateY: -row * cell }],
    };
  });

  if (frame === null) {
    return <View accessible={false} style={{ width: size, height: size }} />;
  }
  const sheetSize = {
    width: BOT_PET_COLUMNS * cell,
    height: Math.ceil(frame.sheet.states.length / 2) * cell,
  };
  return (
    <View
      accessible={false}
      importantForAccessibility="no-hide-descendants"
      style={{ width: size, height: size }}
    >
      <View
        style={{
          position: "absolute",
          left: Math.round(fit.left * size),
          top: Math.round(fit.top * size),
          width: cell,
          height: cell,
          overflow: "hidden",
        }}
      >
        <Animated.View style={[sheetSize, animatedStyle]}>
          <Image
            source={frame.source}
            // One decode at the sheet's own size, shared by every avatar of the pet.
            allowDownscaling={false}
            cachePolicy="memory-disk"
            contentFit="fill"
            transition={null}
            style={sheetSize}
          />
        </Animated.View>
      </View>
    </View>
  );
}
