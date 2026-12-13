import { describe, expect, it } from "vite-plus/test";

import {
  BOT_PAIR_REQUESTS_PER_WINDOW,
  BOT_REQUEST_MAX_DEPTH,
  botRequestRefusal,
} from "./botMessageLimits.ts";

describe("botRequestRefusal", () => {
  it.each([
    [{ depth: 1, repliesToAnswer: false, pairRequests: 0 }, null],
    [{ depth: BOT_REQUEST_MAX_DEPTH, repliesToAnswer: false, pairRequests: 0 }, null],
    [{ depth: BOT_REQUEST_MAX_DEPTH + 1, repliesToAnswer: false, pairRequests: 0 }, "deep"],
    [{ depth: 1, repliesToAnswer: true, pairRequests: 0 }, "no reply"],
    [{ depth: 1, repliesToAnswer: false, pairRequests: BOT_PAIR_REQUESTS_PER_WINDOW - 1 }, null],
    [{ depth: 1, repliesToAnswer: false, pairRequests: BOT_PAIR_REQUESTS_PER_WINDOW }, "hour"],
  ] as const)("%o refuses with %s", (input, refusal) => {
    const result = botRequestRefusal(input);
    if (refusal === null) expect(result).toBeNull();
    else expect(result).toContain(refusal);
  });
});
