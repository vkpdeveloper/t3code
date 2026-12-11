import { describe, expect, it } from "vite-plus/test";

import { classifyCodexDrawFailure, codexFailureExcerpt } from "./CodexImageGeneration.ts";

describe("Codex drawing failures", () => {
  it.each([
    ["You've hit your usage limit. Upgrade to Pro or try again in 2 hours.", "usage-limit"],
    ["exceeded retry limit, last status: 429 Too Many Requests", "usage-limit"],
    [
      "unexpected status 401 Unauthorized: Your authentication token has expired. Please try signing in again.",
      "signed-out",
    ],
    [
      "The 'gpt-5-codex' model is not supported when using Codex with a ChatGPT account.",
      "model-unsupported",
    ],
    [
      "stream disconnected before completion: error sending request for url (https://chatgpt.com/backend-api/codex/responses)",
      "network",
    ],
    ["thread 'main' panicked at core/src/codex.rs:120:5", "codex-error"],
  ] as const)("reads %j as %s", (output, reason) => {
    expect(classifyCodexDrawFailure(output)).toBe(reason);
  });

  it("keeps keys, tokens and the home path out of what it shows and logs", () => {
    const excerpt = codexFailureExcerpt(
      [
        "\u001b[31mERROR\u001b[0m request failed for /home/user/.codex/auth.json",
        "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl",
        'api_key="sk-proj-abcdefghijklmnop1234"',
        "refresh_token=0123456789abcdef0123456789abcdef0123456789",
      ].join("\n"),
      "/home/user",
    );
    expect(excerpt).toBe(
      [
        "ERROR request failed for ~/.codex/auth.json",
        "Authorization: Bearer [redacted]",
        'api_key="[redacted]"',
        "refresh_token=[redacted]",
      ].join("\n"),
    );
    expect(codexFailureExcerpt("word ".repeat(1_000), "/home/user")).toHaveLength(1_000);
  });
});
