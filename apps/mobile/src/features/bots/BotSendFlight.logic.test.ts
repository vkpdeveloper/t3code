import { afterEach, expect, it, vi } from "vite-plus/test";

import {
  captureSendFlight,
  claimSendFlight,
  currentSendFlight,
  dropUnclaimedSendFlight,
  SEND_FLIGHT_CLAIM_MS,
} from "./BotSendFlight.logic";

afterEach(() => {
  vi.useRealTimers();
});

const origin = (at: number) => ({ text: "Ship it", x: 20, centerY: 700, width: 280, at });

it("lends the sent text to one row, and never leaves it over the composer", () => {
  vi.useFakeTimers();
  // One row takes a capture; the next fresh row rises as before.
  captureSendFlight(origin(1_000));
  expect(claimSendFlight(1_100)).toEqual(origin(1_000));
  expect(claimSendFlight(1_101)).toBeNull();
  // A claimed capture outlives its claim window and a late failure report: its row ends it.
  vi.advanceTimersByTime(SEND_FLIGHT_CLAIM_MS);
  dropUnclaimedSendFlight();
  expect(currentSendFlight()).not.toBeNull();

  // A send that made no row lets the text go, at once or when the window lapses.
  captureSendFlight(origin(2_000));
  dropUnclaimedSendFlight();
  expect(currentSendFlight()).toBeNull();
  captureSendFlight(origin(3_000));
  vi.advanceTimersByTime(SEND_FLIGHT_CLAIM_MS);
  expect(currentSendFlight()).toBeNull();
  expect(claimSendFlight(3_000)).toBeNull();
});
