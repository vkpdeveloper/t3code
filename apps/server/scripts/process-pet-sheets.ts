#!/usr/bin/env node
import * as NodeRuntime from "@effect/platform-node/NodeRuntime";
import * as NodeServices from "@effect/platform-node/NodeServices";
import { BOT_PET_BASE_STATES } from "@t3tools/contracts";
import * as Console from "effect/Console";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";
import { Command, Flag } from "effect/cli";

import { processRawSheet } from "../src/bots/pets/PetSheet.ts";

export class PetSheetsFailedError extends Schema.TaggedError<PetSheetsFailedError>()(
  "PetSheetsFailedError",
  { failed: Schema.Number },
) {
  override get message(): string {
    return `${this.failed} pet sheet(s) could not be processed.`;
  }
}

/** Keys, checks and normalizes every raw `<pet>.png` in `input`, writing the results to `output`. */
export const processPetSheets = Effect.fn("processPetSheets")(function* (input: {
  readonly input: string;
  readonly output: string;
}) {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const names = (yield* fileSystem.readDirectory(input.input))
    .filter((name) => name.toLowerCase().endsWith(".png"))
    .toSorted();
  yield* fileSystem.makeDirectory(input.output, { recursive: true });
  let failed = 0;
  for (const name of names) {
    const raw = yield* fileSystem.readFile(path.join(input.input, name));
    const processed = yield* processRawSheet(raw, BOT_PET_BASE_STATES.length).pipe(Effect.result);
    if (processed._tag === "Failure") {
      failed += 1;
      yield* Console.error(`${name}: ${processed.failure.message}`);
      continue;
    }
    yield* fileSystem.writeFile(path.join(input.output, name.toLowerCase()), processed.success);
    yield* Console.log(`${name}: ${processed.success.byteLength} bytes`);
  }
  if (failed > 0) return yield* new PetSheetsFailedError({ failed });
});

const command = Command.make(
  "process-pet-sheets",
  {
    input: Flag.String("input").pipe(
      Flag.withDescription("Folder of raw built-in pet sheets on magenta, one <pet>.png each."),
    ),
    output: Flag.String("output").pipe(
      Flag.withDescription("Where the web app serves pet sheets from."),
      Flag.optional,
    ),
  },
  ({ input, output }) =>
    Effect.gen(function* () {
      const path = yield* Path.Path;
      const webPets = path.resolve(import.meta.dirname, "../../web/public/bots/pets");
      yield* processPetSheets({ input, output: Option.getOrElse(output, () => webPets) });
    }),
).pipe(Command.withDescription("Process raw built-in pet art into web pet sheets."));

if (import.meta.main) {
  Command.run(command, { version: "0.0.0" }).pipe(
    Effect.provide(NodeServices.layer),
    NodeRuntime.runMain,
  );
}
