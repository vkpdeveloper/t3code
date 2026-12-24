import type { SelectProviderOptionDescriptor } from "@t3tools/contracts/model";
import { ProviderInstanceId } from "@t3tools/contracts/providerInstance";
import { describe, expect, it } from "vite-plus/test";

import {
  cappedReasoning,
  reasoningChoice,
  reasoningControl,
  withReasoning,
} from "./botReasoning.ts";

const control = (id: string, levels: ReadonlyArray<string>): SelectProviderOptionDescriptor => ({
  id,
  label: "Reasoning",
  type: "select",
  options: levels.map((level) => ({ id: level, label: level })),
});

describe("bot reasoning", () => {
  it("picks the model's highest level under the user's limit, never one that turns it off", () => {
    const codex = control("reasoningEffort", ["minimal", "low", "medium", "high", "xhigh"]);
    expect(reasoningChoice(codex, cappedReasoning("xhigh", "medium"))).toBe("medium");
    expect(reasoningChoice(codex, cappedReasoning("low", "high"))).toBe("low");

    // Above xhigh is never the bot's to pick; a model without xhigh gets its high.
    const claude = control("effort", ["low", "medium", "high", "max"]);
    expect(reasoningChoice(claude, "xhigh")).toBe("high");

    const coarse = control("thinking_level", ["minimal", "high"]);
    expect(reasoningChoice(coarse, "medium")).toBeUndefined();
  });

  it("finds the reasoning control and goes back to the default by dropping only its pick", () => {
    const effort = control("effort", ["low", "high"]);
    expect(reasoningControl([{ id: "fastMode", label: "Fast", type: "boolean" }, effort])?.id).toBe(
      "effort",
    );

    const selection = {
      instanceId: ProviderInstanceId.make("claudeAgent"),
      model: "claude-opus",
      options: [
        { id: "fastMode", value: true },
        { id: "effort", value: "high" },
      ],
    };
    expect(withReasoning(selection, effort, "low").options).toEqual([
      { id: "fastMode", value: true },
      { id: "effort", value: "low" },
    ]);
    expect(withReasoning(selection, effort, undefined).options).toEqual([
      { id: "fastMode", value: true },
    ]);
    expect(
      withReasoning({ ...selection, options: [selection.options[1]!] }, effort, undefined),
    ).not.toHaveProperty("options");
  });
});
