import * as NodeServices from "@effect/platform-node/NodeServices";
import { describe, expect, it } from "@effect/vitest";
import {
  BOT_PET_BASE_STATES,
  BOT_PET_CELL_SIZE,
  ImageGenerationFailedError,
  type BotPetJob,
} from "@t3tools/contracts";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Ref from "effect/Ref";
import * as Stream from "effect/Stream";

import { createPendingAttachmentId } from "../../attachmentStore.ts";
import * as ServerConfig from "../../config.ts";
import * as BotPets from "./BotPets.ts";
import { decodePng, encodePng, type RgbaImage } from "./PetSheet.ts";

/** Clean grid art on magenta, as the image model is asked to draw it. */
const gridArt = (columns: number, rows: number): Uint8Array => {
  const cell = 40;
  const data = new Uint8Array(columns * cell * rows * cell * 4);
  for (let y = 0; y < rows * cell; y += 1) {
    for (let x = 0; x < columns * cell; x += 1) {
      const inside = x % cell >= 10 && x % cell < 30 && y % cell >= 8 && y % cell < 34;
      data.set(inside ? [200, 120, 60, 255] : [255, 0, 255, 255], (y * columns * cell + x) * 4);
    }
  }
  return encodePng({ width: columns * cell, height: rows * cell, data } satisfies RgbaImage);
};

/** Draws learned motions as 2 x 2 grids and photo rows as 4 x 2; fails the call numbered `failOn`. */
const layerFakeCodex = (failOn?: number) =>
  Layer.effect(
    BotPets.BotPetImageGeneration,
    Effect.gen(function* () {
      const calls = yield* Ref.make(0);
      return BotPets.BotPetImageGeneration.of({
        resolve: Effect.succeed({
          checkAvailable: Effect.void,
          generate: ({ prompt }) =>
            Ref.updateAndGet(calls, (count) => count + 1).pipe(
              Effect.flatMap((call) =>
                call === failOn
                  ? Effect.fail(new ImageGenerationFailedError({ stage: "exit" }))
                  : Effect.succeed(
                      prompt.includes("2 columns and 2 rows") ? gridArt(2, 2) : gridArt(4, 2),
                    ),
              ),
            ),
        }),
      });
    }),
  );

const layerPets = (failOn?: number) =>
  BotPets.layer.pipe(
    Layer.provideMerge(layerFakeCodex(failOn)),
    Layer.provideMerge(ServerConfig.layerTest(process.cwd(), { prefix: "t3-bot-pets-" })),
    Layer.provideMerge(NodeServices.layer),
  );

const settled = (pets: BotPets.BotPets["Service"], jobId: string) =>
  pets.jobs.pipe(
    Stream.map((jobs) => jobs.find((job) => job.id === jobId)),
    Stream.filter((job): job is BotPetJob => job?.status === "ready" || job?.status === "failed"),
    Stream.runHead,
    Effect.map(Option.getOrThrow),
  );

const uploadPhoto = Effect.gen(function* () {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const config = yield* ServerConfig.ServerConfig;
  const attachmentId = createPendingAttachmentId(".png");
  yield* fileSystem.writeFile(
    path.join(config.attachmentsDir, `${attachmentId}.png`),
    gridArt(1, 1),
  );
  return attachmentId;
});

const listTree = (directory: string) =>
  Effect.gen(function* () {
    const fileSystem = yield* FileSystem.FileSystem;
    return yield* fileSystem
      .readDirectory(directory, { recursive: true })
      .pipe(Effect.orElseSucceed((): ReadonlyArray<string> => []));
  });

describe("BotPets", () => {
  it.effect("makes a pet from a photo, then appends and forgets a learned motion", () =>
    Effect.gen(function* () {
      const pets = yield* BotPets.BotPets;
      const created = yield* pets.create({
        photoAttachmentId: yield* uploadPhoto,
        name: "Miso",
        species: "cat",
      });
      expect(yield* settled(pets, created.id)).toMatchObject({
        status: "ready",
        progress: { done: 5, total: 5 },
      });
      const [pet] = (yield* pets.list).custom;
      expect(pet).toMatchObject({ id: created.petId, label: "Miso", states: BOT_PET_BASE_STATES });

      const learned = yield* pets.learnMotion({ petId: created.petId, motion: "Zoomies!" });
      expect(yield* settled(pets, learned.id)).toMatchObject({
        status: "ready",
        stateId: "zoomies",
      });
      const [withMotion] = (yield* pets.list).custom;
      expect(withMotion?.states).toEqual([...BOT_PET_BASE_STATES, "zoomies"]);
      const sheet = yield* BotPets.findBotPetSheet(created.petId);
      const fileSystem = yield* FileSystem.FileSystem;
      const image = yield* decodePng(yield* fileSystem.readFile(sheet!.path));
      expect([image.width, image.height]).toEqual([8 * BOT_PET_CELL_SIZE, 6 * BOT_PET_CELL_SIZE]);

      yield* pets.forgetMotion({ petId: created.petId, stateId: "zoomies" });
      const [forgotten] = (yield* pets.list).custom;
      expect(forgotten?.states).toEqual(BOT_PET_BASE_STATES);
      // The replaced sheet is removed, so only the current one is left.
      const files = yield* listTree(
        BotPets.botPetsDir(yield* ServerConfig.ServerConfig, yield* Path.Path),
      );
      expect(files.filter((name) => /sheet-[\w]+\.png$/u.test(name))).toHaveLength(1);
    }).pipe(Effect.provide(layerPets())),
  );

  it.effect("a failed generation leaves no pet and no staged files behind", () =>
    Effect.gen(function* () {
      const pets = yield* BotPets.BotPets;
      const job = yield* pets.create({
        photoAttachmentId: yield* uploadPhoto,
        name: "Biscuit",
        species: "dog",
      });
      expect(yield* settled(pets, job.id)).toMatchObject({
        status: "failed",
        failure: "image-generation-failed",
        progress: { done: 2, total: 5 },
      });
      expect((yield* pets.list).custom).toEqual([]);
      const path = yield* Path.Path;
      const petsDir = BotPets.botPetsDir(yield* ServerConfig.ServerConfig, path);
      expect(yield* listTree(petsDir)).toEqual([".staging"]);
    }).pipe(Effect.provide(layerPets(3))),
  );
});
