import { botPetCareMotion } from "@t3tools/client-runtime/bots";
import { BotPetId, type BotPetCare, learnedBotPetStates } from "@t3tools/contracts/botPets";
import type {
  DesktopPetBubble,
  DesktopPetOverlayBridge,
  DesktopPetOverlayLayout,
  DesktopPetOverlayRect,
  DesktopPetOverlaySnapshot,
  DesktopPetVisual,
} from "@t3tools/contracts/ipc";
import { T, useGT, Var } from "gt-react";
import { EyeIcon, MicIcon, XIcon } from "~/lib/icons";
import {
  type CSSProperties,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";

import { useStableCallback } from "~/hooks/useStableCallback";
import { cn } from "~/lib/utils";
import { BotPetAvatar } from "../BotPetAvatar";
import type { BotPet } from "../petRegistry";
import {
  bubbleTier,
  type BubbleTier,
  CALL_SLOW_MS,
  fidgetDelayMs,
  fidgetState,
  followMove,
  hasWalkCycle,
  petRoam,
  roamState,
  roamDelayMs,
  roamMove,
} from "./desktopPetsLogic";
import { PetChatBubble } from "./PetChatBubble";

const ANCHOR_KEY = "t3code:desktop-pet:anchor:v1";
// A state change plays its motion this long, then the pet holds a still frame.
const PLAY_MS = 2_400;
const CALLING_REPEAT_MS = 10_000;
const ERROR_MS = 6_000;
const TRANSCRIPT_MS = 2_000;
const SWAP_MS = 700;
const DOUBLE_CLICK_MS = 250;
// The bubble a click opened folds away this long after the pointer left it.
const CHAT_MS = 12_000;
// Pressing the pet this long without moving talks to it; letting go sends.
const HOLD_TO_TALK_MS = 400;
// The pet looks around while it takes a look at the user's screen.
const LOOKING_MS = 2_400;
const DRAG_THRESHOLD_PX = 4;
const MIN_SIZE = 56;
const MAX_SIZE = 220;
const VISIT_WALK_PX_PER_S = 140;
const VISIT_BYE_MS = 1_500;
// Two loops of a sitting motion: a blink, a head tilt, a look around.
const FIDGET_MS = 1_700;
const BUBBLE_GAP = 6;
// Built-in sheets draw pets facing left, so facing right mirrors them.
const mirrored = (facingRight: boolean) => facingRight && "-scale-x-100";

const reducedMotionQuery = () => window.matchMedia("(prefers-reduced-motion: reduce)");
// A zoom change resizes the page's viewport, so a resize is when to read it again.
function subscribeResize(listener: () => void) {
  window.addEventListener("resize", listener);
  return () => window.removeEventListener("resize", listener);
}
function subscribeReducedMotion(listener: () => void) {
  const query = reducedMotionQuery();
  query.addEventListener("change", listener);
  return () => query.removeEventListener("change", listener);
}

function readAnchor(): { x: number; y: number } | null {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(ANCHOR_KEY) ?? "null");
    if (
      typeof value === "object" &&
      value !== null &&
      "x" in value &&
      "y" in value &&
      typeof value.x === "number" &&
      typeof value.y === "number"
    ) {
      return { x: value.x, y: value.y };
    }
  } catch {
    // A damaged value starts the pet in the corner.
  }
  return null;
}

const drawable = (visual: DesktopPetVisual, name: string): BotPet => ({
  id: BotPetId.make(visual.petId),
  label: name,
  custom: false,
  base: visual.base,
  overlay: visual.overlay,
  learned: learnedBotPetStates([...visual.base.states, ...(visual.overlay?.states ?? [])]),
  moods: visual.moods,
  fit: visual.fit,
});

type Visitor = NonNullable<DesktopPetOverlaySnapshot["visitor"]>;

interface Showing {
  readonly bubble: DesktopPetBubble;
  readonly tier: BubbleTier;
}

/**
 * The one pet on the desktop. Its window is clear and only the pet and its bubble take clicks. It
 * plays a motion briefly when something changes, fidgets now and then at rest, and otherwise holds
 * a still frame, so a resting pet costs almost no repaints. A stroll glides it across the window.
 */
export function DesktopPetsOverlay({ bridge }: { readonly bridge: DesktopPetOverlayBridge }) {
  const [update, setUpdate] = useState<{
    readonly snapshot: DesktopPetOverlaySnapshot;
    readonly layout: DesktopPetOverlayLayout;
  } | null>(null);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the desktop sends the pet over IPC, and places it where it was left
  useEffect(() => {
    const anchor = readAnchor();
    if (anchor !== null) bridge.restore(anchor);
    return bridge.onSnapshot((snapshot, layout) => setUpdate({ snapshot, layout }));
  }, [bridge]);
  if (update?.snapshot.pet == null) return null;
  return <DesktopPet bridge={bridge} snapshot={update.snapshot} layout={update.layout} />;
}

function DesktopPet({
  bridge,
  snapshot,
  layout,
}: {
  readonly bridge: DesktopPetOverlayBridge;
  readonly snapshot: DesktopPetOverlaySnapshot;
  readonly layout: DesktopPetOverlayLayout;
}) {
  const gt = useGT();
  const pet = snapshot.pet!;
  const size = layout.size;
  const text = Math.min(Math.max(size / 96, 1), 1.3);
  // The app's zoom reaches this page too; the pet draws at the inverse so its numbers are the
  // desktop's pixels, and what it measures is scaled back before the desktop hears it.
  const zoom = useSyncExternalStore(subscribeResize, () => bridge.zoomFactor());
  const reducedMotion = useSyncExternalStore(
    subscribeReducedMotion,
    () => reducedMotionQuery().matches,
  );
  const roam = petRoam(pet.visual.petId);
  const [hovered, setHovered] = useState(false);
  const [drag, setDrag] = useState<{
    readonly pointerId: number;
    readonly startX: number;
    readonly startY: number;
    readonly moved: boolean;
  } | null>(null);
  const travel = layout.travel;
  const walking = travel !== null;
  const [facingRight, setFacingRight] = useState(false);
  if (travel !== null && travel.dx !== 0 && travel.dx > 0 !== facingRight) {
    setFacingRight(travel.dx > 0);
  }
  const clickTimer = useRef<number | null>(null);

  // Remembers where the pet was left, for the next launch.
  const anchorX = layout.anchor.x;
  const anchorY = layout.anchor.y;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- stores the pet's place on screen
  useEffect(() => {
    localStorage.setItem(ANCHOR_KEY, JSON.stringify({ x: anchorX, y: anchorY }));
  }, [anchorX, anchorY]);

  // A brief play of each new state, like the sidebar pets.
  const [lastStatus, setLastStatus] = useState(pet.status);
  const [playing, setPlaying] = useState(false);
  if (lastStatus !== pet.status) {
    setLastStatus(pet.status);
    setPlaying(true);
  }
  // Swapping pets: the old one dozes off and fades, the new one says hello in the same spot.
  const [shownKey, setShownKey] = useState(pet.key);
  const [leaving, setLeaving] = useState<{ visual: DesktopPetVisual; name: string } | null>(null);
  const [previous, setPrevious] = useState({ visual: pet.visual, name: pet.name });
  if (shownKey !== pet.key) {
    setShownKey(pet.key);
    setLeaving(previous);
    setPlaying(true);
  }
  if (previous.visual !== pet.visual || previous.name !== pet.name) {
    setPrevious({ visual: pet.visual, name: pet.name });
  }

  // Bubbles: one at a time. Replies already there when the pet appears are not popped, except
  // a morning brief still waiting for the user.
  const [seen, setSeen] = useState<ReadonlySet<string>>(
    () =>
      new Set(
        snapshot.bubbles.flatMap((bubble) =>
          bubble.messageId === null || bubble.brief === true ? [] : [bubble.id],
        ),
      ),
  );
  const [queue, setQueue] = useState<ReadonlyArray<DesktopPetBubble>>([]);
  const [showing, setShowing] = useState<Showing | null>(null);
  const [unread, setUnread] = useState<DesktopPetBubble | null>(null);
  // A click opened its last message, the card that waits on the user, and a reply.
  const [chatOpen, setChatOpen] = useState(false);
  const [typing, setTyping] = useState(false);
  const [draft, setDraft] = useState("");
  const [chatKey, setChatKey] = useState(pet.key);
  if (chatKey !== pet.key) {
    setChatKey(pet.key);
    setChatOpen(false);
    setDraft("");
  }
  const [answeredCard, setAnsweredCard] = useState<string | null>(null);
  if (answeredCard !== null && answeredCard !== pet.chat?.card?.id) setAnsweredCard(null);
  const chat = chatOpen ? (pet.chat ?? null) : null;
  if (typing && chat === null) setTyping(false);
  const takesKeyboard = typing && chat !== null;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the pet's window takes the keyboard only while the reply field is open
  useEffect(() => {
    if (!takesKeyboard) return;
    bridge.setTyping?.(true);
    return () => bridge.setTyping?.(false);
  }, [bridge, takesKeyboard]);
  const fresh = snapshot.bubbles.filter((bubble) => !seen.has(bubble.id));
  if (fresh.length > 0 && chat !== null) {
    // The open chat shows a new message itself; anything else waits until it closes.
    setSeen(new Set([...seen, ...fresh.map((bubble) => bubble.id)]));
    setQueue([
      ...queue,
      ...fresh.filter((bubble) => bubble.messageId === null || bubble.brief === true),
    ]);
  } else if (fresh.length > 0) {
    setSeen(new Set([...seen, ...fresh.map((bubble) => bubble.id)]));
    const replies = fresh.filter((bubble) => bubble.reply || bubble.brief === true);
    const rest = fresh.filter((bubble) => !bubble.reply && bubble.brief !== true);
    const reply = replies.at(-1);
    if (reply !== undefined) {
      // A reply to what the user said goes first, ahead of anything waiting.
      setShowing({ bubble: reply, tier: bubbleTier(reply.text) });
      setQueue([...(showing === null ? [] : [showing.bubble]), ...queue, ...rest]);
    } else if (showing === null && rest[0] !== undefined) {
      setShowing({ bubble: rest[0], tier: bubbleTier(rest[0].text) });
      setQueue([...queue, ...rest.slice(1)]);
    } else {
      setQueue([...queue, ...rest]);
    }
  }
  // A need another bot no longer has is not worth saying.
  const live = new Set(snapshot.bubbles.map((bubble) => bubble.id));
  const stale = (bubble: DesktopPetBubble) =>
    bubble.id.startsWith("relay:") && !live.has(bubble.id);
  if (queue.some(stale)) setQueue(queue.filter((bubble) => !stale(bubble)));
  // A reply the user has since read in its chat is no longer news.
  if (
    unread !== null &&
    snapshot.bubbles.some((bubble) => bubble.id === unread.id && bubble.read)
  ) {
    setUnread(null);
  }

  const next = () => {
    if (showing?.bubble.brief === true) bridge.act({ kind: "brief-seen" });
    const [head, ...rest] = queue;
    setShowing(head === undefined ? null : { bubble: head, tier: bubbleTier(head.text) });
    setQueue(rest);
  };
  const expire = useStableCallback(() => {
    if (showing?.bubble.messageId != null) setUnread(showing.bubble);
    next();
  });
  // Each bubble gets its reading time, paused while the pointer is on it.
  const timing = useRef<{ id: string | null; remaining: number }>({ id: null, remaining: 0 });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- folds a bubble into an unread dot once read
  useEffect(() => {
    // The morning brief stays until the user dismisses or opens it.
    if (showing === null || hovered || showing.bubble.brief === true) return;
    if (timing.current.id !== showing.bubble.id) {
      timing.current = { id: showing.bubble.id, remaining: showing.tier.ms };
    }
    const startedAt = Date.now();
    const timer = window.setTimeout(expire, timing.current.remaining);
    return () => {
      window.clearTimeout(timer);
      const left = timing.current.remaining - (Date.now() - startedAt);
      timing.current = { ...timing.current, remaining: Math.max(1_000, left) };
    };
  }, [showing, hovered, expire]);

  const openChat = () => {
    if (showing?.bubble.brief === true) bridge.act({ kind: "brief-seen" });
    setShowing(null);
    setUnread(null);
    setErrorShown(null);
    setChatOpen(true);
  };
  const closeChat = () => {
    setChatOpen(false);
    if (showing === null) next();
  };
  useTimeout(chat !== null && !hovered && !typing, CHAT_MS, closeChat);
  // A reply that could not be sent goes back in its field.
  const [sent, setSent] = useState("");
  const [lastVoice, setLastVoice] = useState(snapshot.voice);
  if (snapshot.voice !== lastVoice) {
    setLastVoice(snapshot.voice);
    if (lastVoice === "sending" && sent !== "") {
      setSent("");
      if (snapshot.voiceError !== null && draft === "") setDraft(sent);
    }
  }

  const [errorShown, setErrorShown] = useState<string | null>(null);
  const [lastError, setLastError] = useState<string | null>(null);
  if (snapshot.voiceError !== lastError) {
    setLastError(snapshot.voiceError);
    setErrorShown(snapshot.voiceError);
    setAnsweredCard(null);
  }
  const [transcriptShown, setTranscriptShown] = useState<string | null>(null);
  const [lastTranscript, setLastTranscript] = useState<string | null>(null);
  if (snapshot.transcript !== lastTranscript) {
    setLastTranscript(snapshot.transcript);
    setTranscriptShown(snapshot.transcript);
  }
  // Answers from another bot: a happy hop, then the pet tells it.
  const [answered, setAnswered] = useState<"happy" | "talking" | null>(null);
  const [answeredId, setAnsweredId] = useState<string | null>(null);
  if (showing !== null && showing.bubble.reply && showing.bubble.id !== answeredId) {
    setAnsweredId(showing.bubble.id);
    setAnswered(showing.bubble.from === null ? "talking" : "happy");
  }

  // The morning brief arrives with a greeting.
  const [greeting, setGreeting] = useState(false);
  const [greetedId, setGreetedId] = useState<string | null>(null);
  if (showing?.bubble.brief === true && showing.bubble.id !== greetedId) {
    setGreetedId(showing.bubble.id);
    setGreeting(true);
  }
  useTimeout(greeting, PLAY_MS, () => setGreeting(false));

  // Feed or Pet from the menu: one motion, then back to what it was doing.
  const [cared, setCared] = useState<{ readonly state: string; readonly beat: number } | null>(
    null,
  );
  const onCare = useStableCallback((care: BotPetCare) => {
    setCared({
      state: botPetCareMotion(care, drawable(pet.visual, pet.name)),
      beat: (cared?.beat ?? 0) + 1,
    });
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- Feed and Pet arrive from the desktop's menu over IPC
  useEffect(() => bridge.onCare(onCare), [bridge, onCare]);

  // Another bot's pet walks over while the two bots talk, waves, and walks back. One at a time;
  // a visitor already seen does not come back for the same talk.
  const [visit, setVisit] = useState<{
    readonly visitor: Visitor;
    readonly phase: "in" | "here" | "bye" | "out";
  } | null>(null);
  const [visited, setVisited] = useState<ReadonlySet<string>>(new Set());
  const incoming = snapshot.visitor;
  const finishVisit = (id: string) => {
    setVisited((ids) => new Set([...ids, id]));
    setVisit(null);
  };
  if (
    visit === null &&
    incoming !== null &&
    !visited.has(incoming.id) &&
    drag === null &&
    !walking
  ) {
    setVisit({ visitor: incoming, phase: reducedMotion ? "here" : "in" });
  }
  if (visit?.phase === "here" && incoming?.id !== visit.visitor.id) {
    if (reducedMotion) finishVisit(visit.visitor.id);
    else setVisit({ ...visit, phase: "bye" });
  }
  const visiting = visit !== null;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- asks the desktop for room from the screen edge while a visitor is on
  useEffect(() => {
    bridge.visit(visiting);
  }, [bridge, visiting]);

  useTimeout(playing, PLAY_MS, () => setPlaying(false));
  useTimeout(cared !== null, PLAY_MS, () => setCared(null));
  useTimeout(visit?.phase === "here", CALL_SLOW_MS, () => {
    if (visit === null) return;
    if (reducedMotion) finishVisit(visit.visitor.id);
    else setVisit({ ...visit, phase: "bye" });
  });
  useTimeout(visit?.phase === "bye", VISIT_BYE_MS, () => {
    if (visit !== null) setVisit({ ...visit, phase: "out" });
  });
  useTimeout(leaving !== null, SWAP_MS, () => setLeaving(null));
  useTimeout(errorShown !== null, ERROR_MS, () => setErrorShown(null));
  useTimeout(transcriptShown !== null, TRANSCRIPT_MS, () => setTranscriptShown(null));
  useTimeout(answered === "happy", 900, () => setAnswered("talking"));
  useTimeout(answered === "talking", PLAY_MS, () => setAnswered(null));
  // Waiting on another bot holds still, with one calling motion every ten seconds.
  const calling =
    (pet.state === "calling" || pet.state === "answering" || visit?.phase === "here") &&
    !reducedMotion;
  const [callBeat, setCallBeat] = useState(0);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- one calling motion every ten seconds while the pet waits on another bot
  useEffect(() => {
    if (!calling) return;
    const timer = window.setInterval(() => {
      setCallBeat((beat) => beat + 1);
      setPlaying(true);
    }, CALLING_REPEAT_MS);
    return () => window.clearInterval(timer);
  }, [calling]);

  const listening = snapshot.voice !== "idle";
  const watching = pet.watching === true;
  // Told to stop watching, the pet dozes off where it is until the user wakes it.
  const [asleep, setAsleep] = useState(false);
  const [wasWatching, setWasWatching] = useState(watching);
  if (wasWatching !== watching) {
    setWasWatching(watching);
    setAsleep(!watching);
  }
  const dozing =
    asleep &&
    pet.status === "idle" &&
    showing === null &&
    chat === null &&
    !listening &&
    !snapshot.speaking;
  const [looking, setLooking] = useState(false);
  useTimeout(looking, LOOKING_MS, () => setLooking(false));
  const onLookFailed = useStableCallback((reason: string) => {
    setLooking(false);
    setErrorShown(reason);
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- a failed look arrives from the desktop over IPC
  useEffect(() => bridge.onLookFailed(onLookFailed), [bridge, onLookFailed]);
  const flourishing = useRef(pet.flourish);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- lets a waiting stroll see a flourish without restarting its wait
  useLayoutEffect(() => {
    flourishing.current = pet.flourish;
  });
  const canRoam =
    !reducedMotion &&
    pet.status === "idle" &&
    !listening &&
    !hovered &&
    drag === null &&
    showing === null &&
    chat === null &&
    snapshot.call === null &&
    leaving === null &&
    !walking &&
    !dozing &&
    visit === null;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- a resting pet strolls off now and then on a slow timer
  useEffect(() => {
    if (!canRoam) return;
    let timer = 0;
    const stroll = () => {
      // A flourish finishes first; the wait is not started over.
      if (flourishing.current) {
        timer = window.setTimeout(stroll, 2_000);
        return;
      }
      bridge.roam(roamMove(roam, Math.random));
      // The desktop may not take it (near an edge, mid-drag); the stroll starts this wait over.
      timer = window.setTimeout(stroll, roamDelayMs(Math.random));
    };
    timer = window.setTimeout(stroll, roamDelayMs(Math.random));
    return () => window.clearTimeout(timer);
  }, [canRoam, roam, bridge]);

  // While watching, the desktop sends the pet over to sit by the window the user moved to.
  const onFollow = useStableCallback((dx: number) => {
    if (drag !== null || walking || visit !== null || dozing) return;
    if (showing !== null || chat !== null) return;
    bridge.roam(followMove(roam, dx));
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- follow requests arrive from the desktop over IPC
  useEffect(() => bridge.onFollow(onFollow), [bridge, onFollow]);

  // A resting pet blinks or looks around every few seconds, so it never looks frozen.
  // A roll that picks which motion, kept so the pet's sheet decides the motion at render.
  const [fidget, setFidget] = useState<number | null>(null);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- a resting pet's next small motion, on a slow timer
  useEffect(() => {
    if (!canRoam || fidget !== null) return;
    const timer = window.setTimeout(() => setFidget(Math.random()), fidgetDelayMs(Math.random));
    return () => window.clearTimeout(timer);
  }, [canRoam, fidget]);
  useTimeout(fidget !== null, FIDGET_MS, () => setFidget(null));
  const fidgeting = fidget !== null && canRoam;

  // Glides the pet and its bubble across the window for a stroll; the window does not move.
  const mover = useRef<HTMLDivElement>(null);
  const travelDx = travel?.dx ?? 0;
  const travelMs = travel?.ms ?? 0;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- runs the stroll the desktop placed the window for
  useLayoutEffect(() => {
    const element = mover.current;
    if (element === null || travelMs === 0) return;
    const glide = element.animate(
      [{ translate: "0 0" }, { translate: `${travelDx}px 0` }],
      // Even pace: the desktop works out where the pet got to from the time alone.
      { duration: travelMs, easing: "linear", fill: "forwards" },
    );
    // The stroll's end arrives with the pet's new spot, in the same frame this lets go.
    return () => glide.cancel();
  }, [travelDx, travelMs]);

  // Tells the desktop how big the bubble is, so the window makes just enough room for it.
  const bubbleRef = useRef<HTMLDivElement | null>(null);
  const sentRoom = useRef("");
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- sizes the desktop window to what shows beside the pet
  useLayoutEffect(() => {
    const box = bubbleRef.current?.getBoundingClientRect();
    // A little extra for the corner badge a bubble can wear.
    const room =
      box === undefined
        ? { width: 0, height: 0 }
        : { width: Math.ceil(box.width * zoom) + 16, height: Math.ceil(box.height * zoom) + 8 };
    const serialized = `${room.width}x${room.height}`;
    if (serialized === sentRoom.current) return;
    sentRoom.current = serialized;
    bridge.setRoom(room);
  });

  // Tells the desktop which parts of the window are the pet, so the rest lets clicks through.
  const root = useRef<HTMLDivElement>(null);
  const sentRects = useRef("");
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- reports the pet's clickable areas to the desktop window
  useLayoutEffect(() => {
    const rects: Array<DesktopPetOverlayRect> = [];
    for (const element of root.current?.querySelectorAll("[data-pet-hit]") ?? []) {
      const box = element.getBoundingClientRect();
      rects.push({
        x: box.x * zoom,
        y: box.y * zoom,
        width: box.width * zoom,
        height: box.height * zoom,
      });
    }
    const serialized = JSON.stringify(rects);
    if (serialized === sentRects.current) return;
    sentRects.current = serialized;
    bridge.setHitRects(rects);
  });
  const interactive = useRef(false);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- takes the mouse only over the pet, from moves the desktop forwards while it lets clicks through
  useEffect(() => {
    const onMove = (event: MouseEvent) => {
      const over =
        drag !== null ||
        (event.target instanceof Element && event.target.closest("[data-pet-hit]") !== null);
      if (over === interactive.current) return;
      interactive.current = over;
      bridge.setInteractive(over);
    };
    document.addEventListener("mousemove", onMove);
    return () => document.removeEventListener("mousemove", onMove);
  }, [bridge, drag]);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- clears a pending single click when the pet goes
  useEffect(
    () => () => {
      if (clickTimer.current !== null) window.clearTimeout(clickTimer.current);
    },
    [],
  );

  const look = () => {
    closeChat();
    setLooking(true);
    bridge.act({ kind: "look" });
  };
  const sendReply = () => {
    const text = draft.trim();
    if (text === "") return;
    bridge.act({ kind: "reply", key: pet.key, text });
    setSent(text);
    setDraft("");
    closeChat();
  };
  // A click opens the pet's last message and closes it again, and a double click opens its chat in
  // the app. Holding the pet talks, and a first click on a dozing pet only wakes it.
  const onClick = () => {
    if (clickTimer.current !== null) {
      window.clearTimeout(clickTimer.current);
      clickTimer.current = null;
      setAsleep(false);
      bridge.act({ kind: "open", key: pet.key });
      return;
    }
    clickTimer.current = window.setTimeout(() => {
      clickTimer.current = null;
      if (dozing) {
        setAsleep(false);
      } else if (snapshot.speaking) {
        bridge.act({ kind: "stop-speaking" });
      } else if (listening) {
        bridge.act({ kind: "voice" });
      } else if (chat !== null) {
        closeChat();
      } else {
        openChat();
      }
    }, DOUBLE_CLICK_MS);
  };
  const holdTimer = useRef<number | null>(null);
  const [holding, setHolding] = useState(false);
  const cancelHold = () => {
    if (holdTimer.current !== null) window.clearTimeout(holdTimer.current);
    holdTimer.current = null;
  };
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- clears a pending hold when the pet goes
  useEffect(
    () => () => {
      if (holdTimer.current !== null) window.clearTimeout(holdTimer.current);
    },
    [],
  );

  const state =
    leaving !== null
      ? "greeting"
      : cared !== null
        ? cared.state
        : walking
          ? roamState(roam, pet.visual)
          : listening
            ? "thinking"
            : looking
              ? "searching"
              : dozing
                ? "sleeping"
                : snapshot.speaking
                  ? "talking"
                  : (answered ??
                    (greeting || (hovered && pet.status === "idle")
                      ? "greeting"
                      : fidgeting
                        ? fidgetState(pet.visual, () => fidget ?? 0)
                        : pet.state));
  const animate =
    !reducedMotion &&
    !dozing &&
    (walking ||
      looking ||
      fidgeting ||
      cared !== null ||
      playing ||
      pet.flourish ||
      hovered ||
      snapshot.speaking ||
      answered !== null ||
      greeting);

  const voiceText =
    snapshot.voice === "listening"
      ? gt`Listening. Let go to send.`
      : snapshot.voice === "transcribing"
        ? gt`Writing that down…`
        : null;
  const bubbleText = errorShown ?? voiceText;
  const petCenter = layout.petLeft + size / 2;
  const below = layout.below;
  const relay = snapshot.relay;
  const call = snapshot.call;
  const shoulder = Math.round(24 * text);
  // The pet's square, placed from the window edge the last resize kept still, so the pet never
  // jumps whether the window or this page updates first. Everything else is placed from it.
  const frameStyle: CSSProperties = {
    width: size,
    height: size,
    ...(layout.pin.x === "left"
      ? { left: layout.petLeft }
      : layout.pin.x === "right"
        ? { right: layout.width - layout.petLeft - size }
        : { left: `calc(50% + ${layout.petLeft - layout.width / 2}px)` }),
    ...(layout.pin.y === "top"
      ? { top: layout.petTop }
      : { bottom: layout.height - layout.petTop - size }),
  };
  // Centered over the pet (or under it near the top of the screen), kept inside the window.
  const bubbleStyle = (width: number): CSSProperties => ({
    ...(below
      ? { top: `calc(100% + ${BUBBLE_GAP}px)` }
      : { bottom: `calc(100% + ${BUBBLE_GAP}px)` }),
    left: "50%",
    maxWidth: Math.round(width * text),
    translate: `clamp(${4 - petCenter}px, -50%, calc(${layout.width - 4 - petCenter}px - 100%)) 0`,
  });

  // The visitor walks in from the screen edge the window reaches and stands beside the pet.
  const visitFrom = layout.visitFrom;
  const step = Math.round(size * 0.9);
  const spot = visitFrom === "left" ? -step : step;
  const edge = visitFrom === "left" ? -(layout.petLeft + size) : layout.width - layout.petLeft;
  const walkMs = Math.min(
    6_000,
    Math.max(800, (Math.abs(edge - spot) / VISIT_WALK_PX_PER_S) * 1_000),
  );
  const visitPhase = visit?.phase ?? null;
  const visitorId = visit?.visitor.id ?? null;
  const visitorRef = useRef<HTMLSpanElement>(null);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- walks the visitor in from the screen edge and back out, once each way
  useLayoutEffect(() => {
    const element = visitorRef.current;
    if (element === null || visitorId === null || visitFrom === null) return;
    if (visitPhase !== "in" && visitPhase !== "out") return;
    const away = { translate: `${edge - spot}px 0` };
    const there = { translate: "0 0" };
    const walk = element.animate(visitPhase === "in" ? [away, there] : [there, away], {
      duration: walkMs,
      easing: "linear",
      fill: "forwards",
    });
    walk.onfinish = () => {
      if (visitPhase === "out") {
        setVisited((ids) => new Set([...ids, visitorId]));
        setVisit(null);
      } else {
        setVisit((current) => (current === null ? null : { ...current, phase: "here" }));
      }
    };
    return () => walk.cancel();
  }, [visitPhase, visitorId, visitFrom, edge, spot, walkMs]);
  const visitorWalking = visitPhase === "in" || visitPhase === "out";
  // In from the left it walks right; out again it walks left; standing by, it faces the pet.
  const visitorFacesRight = visitPhase === "out" ? visitFrom === "right" : visitFrom === "left";
  const visitorRoam = visit === null ? null : petRoam(visit.visitor.visual.petId);

  return (
    <div
      ref={root}
      className="pointer-events-none fixed inset-0 overflow-hidden"
      style={{ fontSize: Math.round(12 * text), zoom: 1 / zoom }}
    >
      <div className="absolute" style={frameStyle}>
        {travel === null ? null : (
          // Linux draws only the reported areas, so a stroll reports its whole path.
          <span
            data-pet-hit=""
            className="absolute"
            style={{
              left: Math.min(0, travel.dx),
              top: 0,
              width: size + Math.abs(travel.dx),
              height: size,
            }}
          />
        )}
        {visit !== null && visitFrom !== null ? (
          <>
            {visitorWalking ? (
              // Linux draws only the reported areas, so a walk reports its whole path.
              <span
                data-pet-hit=""
                className="absolute"
                style={{
                  left: Math.min(edge, spot),
                  width: Math.abs(edge - spot) + size,
                  height: size,
                  top: 0,
                }}
              />
            ) : null}
            <span
              ref={visitorRef}
              {...(visitorWalking ? {} : { "data-pet-hit": "" })}
              aria-hidden
              className="absolute"
              style={{ left: spot, top: 0, width: size, height: size }}
            >
              <span
                className={cn(
                  "block",
                  mirrored(visitorFacesRight),
                  visitorWalking &&
                    visitorRoam !== null &&
                    !hasWalkCycle(visit.visitor.visual) &&
                    `t3-pet-roam-${visitorRoam}`,
                )}
              >
                <BotPetAvatar
                  key={callBeat}
                  pet={drawable(visit.visitor.visual, visit.visitor.name)}
                  state={
                    visitorWalking && visitorRoam !== null
                      ? roamState(visitorRoam, visit.visitor.visual)
                      : visit.phase === "bye"
                        ? "greeting"
                        : visit.visitor.asks
                          ? "calling"
                          : "answering"
                  }
                  size={size}
                  animate={!reducedMotion && (visitorWalking || visit.phase === "bye" || playing)}
                  hold
                />
              </span>
            </span>
          </>
        ) : null}
      </div>
      <div ref={mover} className="absolute" style={frameStyle}>
        {transcriptShown !== null && bubbleText === null && showing === null && chat === null ? (
          <p
            ref={bubbleRef}
            className="absolute w-max truncate rounded-full bg-popover/80 px-2 text-muted-foreground italic"
            style={bubbleStyle(260)}
          >
            {transcriptShown}
          </p>
        ) : null}
        {bubbleText !== null ? (
          <div
            ref={bubbleRef}
            data-pet-hit=""
            role="status"
            className={cn(
              "pointer-events-auto absolute w-max rounded-xl border bg-popover px-3 py-2 leading-snug text-popover-foreground shadow-md",
              errorShown !== null && "text-destructive-foreground",
            )}
            style={bubbleStyle(260)}
          >
            {bubbleText}
          </div>
        ) : chat !== null ? (
          <PetChatBubble
            ref={bubbleRef}
            style={bubbleStyle(320)}
            name={pet.name}
            chat={chat}
            answering={chat.card !== null && answeredCard === chat.card.id}
            reply={
              bridge.setTyping === undefined
                ? null
                : {
                    open: typing,
                    draft,
                    onOpen: () => setTyping(true),
                    onClose: () => setTyping(false),
                    onDraftChange: setDraft,
                    onSend: sendReply,
                  }
            }
            onAnswer={(approve) => {
              if (chat.card === null) return;
              setAnsweredCard(chat.card.id);
              bridge.act({ kind: "answer-ok", key: pet.key, cardId: chat.card.id, approve });
            }}
            onOpenChat={() => {
              closeChat();
              bridge.act({
                kind: "open",
                key: pet.key,
                ...(chat.messageId === null ? {} : { messageId: chat.messageId }),
              });
            }}
            onLook={layout.canSee ? look : undefined}
            onHover={setHovered}
          />
        ) : showing !== null ? (
          <div
            ref={bubbleRef}
            data-pet-hit=""
            className="pointer-events-auto absolute w-max cursor-pointer rounded-xl border bg-popover px-3 py-2 leading-snug text-popover-foreground shadow-md"
            style={bubbleStyle(showing.tier.width)}
            onPointerEnter={() => setHovered(true)}
            onPointerLeave={() => setHovered(false)}
            onClick={() => {
              if (showing.bubble.id.startsWith("relay:")) {
                bridge.act({ kind: "open", key: showing.bubble.openKey });
              } else if (showing.bubble.brief === true) {
                bridge.act({
                  kind: "open",
                  key: showing.bubble.openKey,
                  ...(showing.bubble.messageId === null
                    ? {}
                    : { messageId: showing.bubble.messageId }),
                });
              }
              next();
            }}
          >
            <p className="line-clamp-5 break-words">{showing.tier.text}</p>
            {showing.tier.more || queue.length > 0 ? (
              <div className="mt-1 flex items-center gap-3 text-muted-foreground">
                {showing.tier.more ? (
                  <button
                    type="button"
                    className="cursor-pointer font-medium text-foreground underline-offset-2 hover:underline"
                    onClick={(event) => {
                      event.stopPropagation();
                      bridge.act({
                        kind: "open",
                        key: showing.bubble.openKey,
                        ...(showing.bubble.messageId === null
                          ? {}
                          : { messageId: showing.bubble.messageId }),
                      });
                    }}
                  >
                    <T>More</T>
                  </button>
                ) : null}
                {queue.length > 0 ? (
                  <span>
                    <T>
                      <Var>{queue.length}</Var> more
                    </T>
                  </span>
                ) : null}
              </div>
            ) : null}
            {showing.bubble.brief === true ? (
              <button
                type="button"
                aria-label={gt`Dismiss`}
                className="absolute -top-2 -right-2 flex size-[1.6em] cursor-pointer items-center justify-center rounded-full border bg-popover text-muted-foreground shadow-sm hover:text-foreground"
                onClick={(event) => {
                  event.stopPropagation();
                  next();
                }}
              >
                <XIcon aria-hidden className="size-[0.9em]" />
              </button>
            ) : showing.bubble.from !== null ? (
              <span className="absolute -top-2 -right-2 rounded-full border bg-popover shadow-sm">
                <BotPetAvatar
                  pet={drawable(showing.bubble.from.visual, showing.bubble.from.name)}
                  state="idle"
                  size={shoulder}
                />
              </span>
            ) : null}
          </div>
        ) : call !== null && call.phase !== "slow" ? (
          <div
            ref={bubbleRef}
            data-pet-hit=""
            className="pointer-events-auto absolute flex w-max items-center gap-1.5 rounded-full border bg-popover py-0.5 ps-0.5 pe-2.5 text-popover-foreground shadow-sm"
            style={bubbleStyle(260)}
            onContextMenu={(event) => {
              event.preventDefault();
              bridge.showMenu("call");
            }}
          >
            {call.visual === null ? null : (
              <BotPetAvatar
                pet={drawable(call.visual, call.text)}
                state="idle"
                size={Math.round(20 * text)}
              />
            )}
            <span>{call.text}</span>
          </div>
        ) : null}
        <div className="absolute inset-0">
          {leaving !== null ? (
            <span className="pointer-events-none absolute inset-0 opacity-60">
              <BotPetAvatar
                pet={drawable(leaving.visual, leaving.name)}
                state="sleeping"
                size={size}
                animate={!reducedMotion}
              />
            </span>
          ) : null}
          <button
            type="button"
            data-pet-hit=""
            aria-label={pet.name}
            className={cn(
              "pointer-events-auto relative block size-full cursor-pointer touch-none outline-none",
              leaving !== null && "opacity-0",
            )}
            onPointerEnter={() => setHovered(true)}
            onPointerLeave={() => setHovered(false)}
            onContextMenu={(event) => {
              event.preventDefault();
              bridge.showMenu("pet");
            }}
            onWheel={(event) => {
              if (!event.metaKey && !event.ctrlKey) return;
              const steps = event.deltaY < 0 ? 1 : -1;
              const scale = Math.min(
                Math.max(snapshot.scale * 1.08 ** steps, MIN_SIZE / layout.baseSize),
                MAX_SIZE / layout.baseSize,
              );
              bridge.act({ kind: "scale", scale: Math.round(scale * 100) / 100 });
            }}
            onPointerDown={(event) => {
              if (event.button !== 0) return;
              event.currentTarget.setPointerCapture(event.pointerId);
              setDrag({
                pointerId: event.pointerId,
                startX: event.screenX,
                startY: event.screenY,
                moved: false,
              });
              cancelHold();
              holdTimer.current = window.setTimeout(() => {
                holdTimer.current = null;
                setHolding(true);
                setAsleep(false);
                setChatOpen(false);
                if (!listening) bridge.act({ kind: "voice" });
              }, HOLD_TO_TALK_MS);
            }}
            onPointerMove={(event) => {
              if (drag === null || drag.pointerId !== event.pointerId) return;
              if (!drag.moved) {
                const distance = Math.hypot(
                  event.screenX - drag.startX,
                  event.screenY - drag.startY,
                );
                if (distance < DRAG_THRESHOLD_PX || holding) return;
                cancelHold();
                setDrag({ ...drag, moved: true });
                bridge.drag("start");
              }
              bridge.drag("move");
            }}
            onPointerUp={(event) => {
              if (drag === null || drag.pointerId !== event.pointerId) return;
              cancelHold();
              setDrag(null);
              if (holding) {
                // Letting go sends what the user said.
                setHolding(false);
                if (listening) bridge.act({ kind: "voice" });
              } else if (drag.moved) bridge.drag("end");
              else onClick();
            }}
            onPointerCancel={() => {
              cancelHold();
              setHolding(false);
              if (drag?.moved === true) bridge.drag("end");
              setDrag(null);
            }}
          >
            <span
              key={`${callBeat}:${cared?.beat ?? 0}`}
              className={cn("block", mirrored(facingRight))}
            >
              <span
                className={cn(
                  "block",
                  walking && !reducedMotion && !hasWalkCycle(pet.visual) && `t3-pet-roam-${roam}`,
                )}
              >
                <BotPetAvatar
                  pet={drawable(pet.visual, pet.name)}
                  state={state}
                  size={size}
                  animate={animate}
                  hold
                  confetti={pet.celebrating === true && state === pet.state}
                />
              </span>
            </span>
            {listening ? (
              <span className="absolute right-0 bottom-1 flex size-[1.6em] items-center justify-center rounded-full bg-destructive text-white shadow-sm">
                <MicIcon aria-hidden className="size-[1em]" />
              </span>
            ) : unread !== null ? (
              <span className="absolute top-[8%] right-[8%] size-[0.8em] rounded-full bg-primary shadow-sm" />
            ) : null}
            {watching ? (
              <span
                role="img"
                aria-label={gt`Watching your screen`}
                className="absolute bottom-1 left-0 flex size-[1.6em] items-center justify-center rounded-full bg-popover text-foreground shadow-sm"
              >
                <EyeIcon aria-hidden className="size-[1em]" />
              </span>
            ) : null}
          </button>
          {relay !== null ? (
            <button
              type="button"
              data-pet-hit=""
              aria-label={relay.text ?? gt`Open chat`}
              className="pointer-events-auto absolute cursor-pointer rounded-full border bg-popover shadow-sm"
              style={{ right: -shoulder / 3, top: -shoulder / 4 }}
              onClick={() => bridge.act({ kind: "open", key: relay.openKey })}
            >
              <BotPetAvatar
                pet={drawable(relay.visual, relay.openKey)}
                state="idle"
                size={shoulder}
              />
              {relay.count > 1 ? (
                <span className="absolute -right-1 -bottom-1 rounded-full bg-primary px-1 text-xs leading-tight font-medium text-primary-foreground tabular-nums">
                  {relay.count}
                </span>
              ) : relay.text !== null ? (
                <span className="absolute -right-0.5 -bottom-0.5 size-[0.7em] rounded-full bg-warning" />
              ) : null}
            </button>
          ) : null}
          {call?.phase === "slow" ? (
            <span
              data-pet-hit=""
              aria-label={call.text}
              className="pointer-events-auto absolute rounded-full border bg-popover shadow-sm"
              style={{ left: -shoulder / 3, top: -shoulder / 4 }}
              onContextMenu={(event) => {
                event.preventDefault();
                bridge.showMenu("call");
              }}
            >
              {call.visual === null ? null : (
                <BotPetAvatar pet={drawable(call.visual, call.text)} state="idle" size={shoulder} />
              )}
            </span>
          ) : null}
        </div>
      </div>
    </div>
  );
}

/** Runs `done` once `active` has held for `ms`. */
function useTimeout(active: boolean, ms: number, done: () => void) {
  const latest = useRef(done);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- keeps the callback current for the timer
  useLayoutEffect(() => {
    latest.current = done;
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- ends a timed overlay moment
  useEffect(() => {
    if (!active) return;
    const timer = window.setTimeout(() => latest.current(), ms);
    return () => window.clearTimeout(timer);
  }, [active, ms]);
}
