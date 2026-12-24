import { BOT_PET_MOVING_STATES, BOT_PET_ONE_SHOT_STATES } from "@t3tools/client-runtime/bots";
import {
  BOT_PET_COLUMNS,
  BOT_PET_FRAMES_PER_STATE,
  botPetStateLoop,
  locateBotPetState,
} from "@t3tools/contracts/botPets";
import { useLayoutEffect, useRef } from "react";
import { AnimationCurve, Image, View, type ViewRef } from "nitro-ui-renderer";

import { useTheme } from "../../ui/theme.ts";
import { isReduceMotionEnabled } from "../../ui/uikit.ts";
import type { BotPetSprite } from "./petSprites.ts";
import { onPetTick } from "./petTicker.ts";

type PetPlayback = "still" | "loop" | "once";

// Ten pieces fanned out evenly, each flying a little further than the last.
const CONFETTI_PIECES = Array.from({ length: 10 }, (_, index) => {
  const angle = (index / 10) * 2 * Math.PI + 0.3;
  const reach = 0.55 + (index % 3) * 0.12;
  return {
    id: index,
    x: Math.cos(angle) * reach,
    y: Math.sin(angle) * reach - 0.15,
    // A turn past 180 would take the shorter way round on iOS.
    turn: (index % 2 === 0 ? 1 : -1) * (120 + index * 5),
  };
});

function ConfettiPiece(props: {
  readonly piece: (typeof CONFETTI_PIECES)[number];
  readonly size: number;
  readonly color: string;
}) {
  const { piece, size } = props;
  const viewRef = useRef<ViewRef | null>(null);
  // Turns inside the view that moves: iOS starts a move and a turn on one view from the wrong place.
  const turningRef = useRef<ViewRef | null>(null);
  useLayoutEffect(() => {
    const view = viewRef.current;
    const turning = turningRef.current;
    if (view === null || turning === null) return;
    const animator = view.animate(0.9, AnimationCurve.EaseOut, () => {
      view.opacity = 0;
      view.setTranslation(piece.x * size, piece.y * size, 0);
      turning.setRotation(piece.turn);
    });
    animator.startAnimation();
    // `true`, or iOS aborts the app when the stopped animator is garbage collected.
    return () => animator.stopAnimation(true);
  }, [piece, size]);
  const width = Math.max(2, Math.round(size / 9));
  return (
    <View
      ref={viewRef}
      layout={{
        position: "absolute",
        left: (size - width) / 2,
        top: (size - width * 1.6) / 2,
        width,
        height: width * 1.6,
      }}
    >
      <View
        ref={turningRef}
        layout={{ flex: 1 }}
        style={{ background: props.color, cornerRadius: 1 }}
      />
    </View>
  );
}

/** A burst of confetti around a pet cheering a win. It plays once, then holds nothing. */
function PetConfetti(props: { readonly size: number }) {
  const theme = useTheme();
  const colors = [theme.primary, theme.warningBackground, "#10b981", "#0ea5e9", "#ec4899"];
  return CONFETTI_PIECES.map((piece) => (
    <ConfettiPiece
      key={piece.id}
      piece={piece}
      size={props.size}
      color={colors[piece.id % colors.length]!}
    />
  ));
}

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
  /** A one-shot burst of confetti while the pet cheers a win. */
  readonly confetti?: boolean;
}) {
  const { pet, size, state } = props;
  const frame = petStateFrame(pet, state);
  const wanted: PetPlayback =
    props.motion === "still" || frame === null
      ? "still"
      : props.once === true
        ? "once"
        : props.loop === true || BOT_PET_MOVING_STATES.has(state)
          ? "loop"
          : BOT_PET_ONE_SHOT_STATES.has(state)
            ? "once"
            : "still";
  const playback = wanted !== "still" && isReduceMotionEnabled() ? "still" : wanted;
  const fit = pet.fit;
  // Whole points for the drawn cell keep every frame edge on a pixel boundary.
  const cell = Math.round(size * fit.cell);
  const x = -(frame?.column ?? 0) * cell;
  const y = -(frame?.row ?? 0) * cell;
  // 0 1 2 3 2 1 for a motion that ends away from where it starts; 0 1 2 3 for a true cycle.
  const loopLength =
    botPetStateLoop(pet.id, state) === "cycle"
      ? BOT_PET_FRAMES_PER_STATE
      : 2 * BOT_PET_FRAMES_PER_STATE - 2;
  // A new state, or a replay, starts the frames over.
  const playKey = `${state}\u0000${props.replayKey ?? 0}`;

  const sheetRef = useRef<ViewRef | null>(null);
  useLayoutEffect(() => {
    const sheet = sheetRef.current;
    if (sheet === null) return;
    const show = (step: number) => sheet.setTranslation(x - step * cell, y, 0);
    show(0);
    if (playback === "still") return;
    let tick = 0;
    const release = onPetTick(() => {
      tick += 1;
      if (playback === "loop") {
        const looped = tick % loopLength;
        show(looped < BOT_PET_FRAMES_PER_STATE ? looped : loopLength - looped);
      } else if (tick < BOT_PET_FRAMES_PER_STATE) {
        show(tick);
      } else {
        show(0);
        release();
      }
    });
    return release;
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- a new state or replay starts the frames over
  }, [cell, loopLength, playback, playKey, x, y]);

  if (frame === null) return <View layout={{ width: size, height: size }} />;
  const sheetLayout = {
    width: BOT_PET_COLUMNS * cell,
    height: Math.ceil(frame.sheet.states.length / 2) * cell,
  };
  return (
    <View layout={{ width: size, height: size }}>
      <View
        layout={{
          position: "absolute",
          left: Math.round(fit.left * size),
          top: Math.round(fit.top * size),
          width: cell,
          height: cell,
          overflow: "hidden",
        }}
      >
        <View
          ref={sheetRef}
          layout={{ position: "absolute", left: 0, top: 0, ...sheetLayout }}
          style={{ translateX: x, translateY: y }}
        >
          <Image
            image={frame.source}
            // One decode at the sheet's own size, shared by every avatar of the pet.
            decodeSize="original"
            resizeMode="stretch"
            layout={sheetLayout}
          />
        </View>
      </View>
      {props.confetti === true && !isReduceMotionEnabled() ? <PetConfetti size={size} /> : null}
    </View>
  );
}
