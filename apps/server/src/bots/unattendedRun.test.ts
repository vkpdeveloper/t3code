import { describe, expect, it } from "vite-plus/test";

import { answerStep, unattendedRunContext } from "./unattendedRun.ts";

describe("answerStep", () => {
  it.each([
    // The request's first run.
    [{ ended: "replied", followUp: false, workPending: false }, "deliver"],
    [{ ended: "replied", followUp: false, workPending: true }, "hold"],
    [{ ended: "quiet", followUp: false, workPending: true }, "hold"],
    [{ ended: "quiet", followUp: false, workPending: false }, "deliver"],
    [{ ended: "failed", followUp: false, workPending: true }, "deliver"],
    // A run the request's work woke.
    [{ ended: "replied", followUp: true, workPending: false }, "deliver"],
    [{ ended: "replied", followUp: true, workPending: true }, "hold"],
    [{ ended: "quiet", followUp: true, workPending: true }, "hold"],
    [{ ended: "quiet", followUp: true, workPending: false }, "partial"],
    [{ ended: "failed", followUp: true, workPending: true }, "partial"],
  ] as const)("%o: %s", (input, step) => {
    expect(answerStep(input)).toBe(step);
  });
});

describe("unattendedRunContext", () => {
  it("starts unattended runs as fresh side conversations unless the bot keeps its conversation", () => {
    expect(unattendedRunContext({ rememberWholeConversation: false })).toEqual({
      freshContext: true,
      sideConversation: true,
    });
    expect(unattendedRunContext({ rememberWholeConversation: true })).toEqual({});
  });
});
