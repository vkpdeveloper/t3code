import { describe, expect, it } from "@effect/vitest";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as ChildProcessSpawner from "effect/process/ChildProcessSpawner";

import * as ProcessRunner from "../processRunner.ts";
import * as ComputerUse from "./ComputerUse.ts";

/** Cua Driver 0.76's JSON for `permissions status --json` and `test --json`, as its CLI prints it. */
const CUA_OUTPUT: Record<string, string> = {
  "permissions status --json": JSON.stringify({
    accessibility: true,
    screen_recording: false,
    screen_recording_capturable: null,
    source: { attribution: "driver-daemon" },
    daemon_running: true,
  }),
  "test --json": JSON.stringify({
    ok: false,
    steps: [
      {
        id: "accessibility",
        status: "pass",
        message: "Cua Driver can use your mouse and keyboard",
      },
      {
        id: "screen_read",
        status: "fail",
        message: "Cua Driver got a blank picture of your screen",
        fix: "Check Screen Recording is on for Cua Driver: run `cua-driver permissions grant`",
      },
    ],
    fixes: [],
    note: null,
    example_prompt: null,
  }),
};

const withComputerUse = <A, E>(
  output: Record<string, string>,
  use: (computerUse: ComputerUse.ComputerUse["Service"]) => Effect.Effect<A, E>,
) =>
  ComputerUse.ComputerUse.use(use).pipe(
    Effect.provide(
      Layer.effect(ComputerUse.ComputerUse, ComputerUse.make).pipe(
        Layer.provide(
          Layer.mergeAll(
            FileSystem.layerNoop({ exists: () => Effect.succeed(true) }),
            Layer.succeed(
              ProcessRunner.ProcessRunner,
              ProcessRunner.ProcessRunner.of({
                run: (input) =>
                  Effect.succeed({
                    stdout: output[input.args.join(" ")] ?? "",
                    stderr: "",
                    code: ChildProcessSpawner.ExitCode(0),
                    timedOut: false,
                    stdoutTruncated: false,
                    stderrTruncated: false,
                    stdoutInvalidUtf8: false,
                    stderrInvalidUtf8: false,
                  }),
              }),
            ),
          ),
        ),
      ),
    ),
    Effect.provideService(HostProcess.Platform, "darwin"),
  );

describe("ComputerUse", () => {
  it.effect("reads Cua Driver's own permissions and check results", () =>
    Effect.gen(function* () {
      expect(yield* withComputerUse(CUA_OUTPUT, (computerUse) => computerUse.status)).toEqual({
        supported: true,
        installed: true,
        accessibility: true,
        screenRecording: false,
      });
      // Without an answer of its own, Cua Driver prints no booleans: unknown, not "off".
      const unknown = {
        "permissions status --json": '{"daemon_running":false,"status":"unknown"}',
      };
      expect(yield* withComputerUse(unknown, (computerUse) => computerUse.status)).toMatchObject({
        accessibility: null,
        screenRecording: null,
      });
      const failure = yield* withComputerUse(CUA_OUTPUT, (computerUse) => computerUse.check).pipe(
        Effect.flip,
      );
      expect(failure.detail).toBe("Cua Driver got a blank picture of your screen.");
    }),
  );
});
