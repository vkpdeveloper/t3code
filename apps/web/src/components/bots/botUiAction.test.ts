import { BOT_UI_ACTION_DATA_MAX_CHARS } from "@t3tools/contracts";
import { describe, expect, it } from "vite-plus/test";

import { readBotUiAction } from "./botUiAction";

describe("readBotUiAction", () => {
  it("reads an action with JSON data", () => {
    expect(
      readBotUiAction({ type: "t3-bot-action", action: "approve", data: { id: 3, ok: true } }),
    ).toEqual({ action: "approve", data: { id: 3, ok: true } });
    expect(readBotUiAction({ type: "t3-bot-action", action: "refresh" })).toEqual({
      action: "refresh",
    });
  });

  it.each([
    { name: "another frame message", message: { type: "t3-html-render-height", height: 4 } },
    { name: "an empty action", message: { type: "t3-bot-action", action: "  " } },
    { name: "a long action", message: { type: "t3-bot-action", action: "a".repeat(101) } },
    { name: "a non-string action", message: { type: "t3-bot-action", action: 7 } },
    {
      name: "data over the cap",
      message: {
        type: "t3-bot-action",
        action: "save",
        data: "x".repeat(BOT_UI_ACTION_DATA_MAX_CHARS),
      },
    },
    { name: "data that is not JSON", message: { type: "t3-bot-action", action: "a", data: 1n } },
  ])("drops $name", ({ message }) => {
    expect(readBotUiAction(message)).toBeNull();
  });
});
