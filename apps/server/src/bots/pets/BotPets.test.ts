import * as NodeServices from "@effect/platform-node/NodeServices";
import { describe, expect, it } from "@effect/vitest";
import {
  BOT_PET_BASE_STATES,
  BOT_PET_CELL_SIZE,
  BotPetId,
  ImageGenerationFailedError,
  type BotPetJob,
} from "@t3tools/contracts/botPets";
import * as Deferred from "effect/Deferred";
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

/**
 * Draws every state as a 2 x 2 grid. Times out on the call numbered `failOn`; with `stopped`, the first
 * call never finishes and completes `stopped` when it is interrupted.
 */
const layerFakeCodex = (options: {
  readonly failOn?: number;
  readonly stopped?: Deferred.Deferred<void>;
  readonly calls?: Ref.Ref<number>;
}) =>
  Layer.effect(
    BotPets.BotPetImageGeneration,
    Effect.gen(function* () {
      const calls = options.calls ?? (yield* Ref.make(0));
      const { failOn, stopped } = options;
      return BotPets.BotPetImageGeneration.of({
        availability: Effect.succeed("available"),
        resolve: Effect.succeed({
          drawnWith: Effect.succeed({ provider: "Codex", reasoningEffort: "low" }),
          generate: () =>
            Ref.updateAndGet(calls, (count) => count + 1).pipe(
              Effect.flatMap((call) =>
                call === 1 && stopped !== undefined
                  ? Effect.never.pipe(
                      Effect.onInterrupt(() => Deferred.succeed(stopped, undefined)),
                    )
                  : call === failOn
                    ? Effect.fail(
                        new ImageGenerationFailedError({
                          stage: "timeout",
                          reason: "timeout",
                          detail: "codex took too long",
                        }),
                      )
                    : Effect.succeed(gridArt(2, 2)),
              ),
            ),
        }),
      });
    }),
  );

const layerPets = (options: Parameters<typeof layerFakeCodex>[0] = {}) =>
  BotPets.layer.pipe(
    Layer.provideMerge(layerFakeCodex(options)),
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
        progress: { done: BOT_PET_BASE_STATES.length, total: BOT_PET_BASE_STATES.length },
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
      expect([image.width, image.height]).toEqual([
        8 * BOT_PET_CELL_SIZE,
        Math.ceil((BOT_PET_BASE_STATES.length + 1) / 2) * BOT_PET_CELL_SIZE,
      ]);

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

  it.effect(
    "a new pet is usable at once, and after a failure draws only what it is missing",
    () => {
      const calls = Ref.makeUnsafe(0);
      return Effect.gen(function* () {
        const pets = yield* BotPets.BotPets;
        const job = yield* pets.create({
          photoAttachmentId: yield* uploadPhoto,
          name: "Biscuit",
          species: "dog",
        });
        expect((yield* pets.list).custom.map((pet) => pet.id)).toEqual([job.petId]);
        expect(yield* settled(pets, job.id)).toMatchObject({
          status: "failed",
          failure: "image-generation-failed",
          timedOut: true,
          drawFailure: "timeout",
          failureDetail: "codex took too long",
          drawnWith: { provider: "Codex", reasoningEffort: "low" },
          startedAt: expect.any(String),
          progress: { done: 2, total: BOT_PET_BASE_STATES.length },
        });
        // The two drawn motions stay; the rest play idle until they are drawn.
        const [partial] = (yield* pets.list).custom;
        expect(partial?.states).toEqual(BOT_PET_BASE_STATES);
        expect(partial?.missing).toEqual(BOT_PET_BASE_STATES.slice(2));

        const retry = yield* pets.drawMissing({ petId: job.petId });
        expect(yield* settled(pets, retry.id)).toMatchObject({
          status: "ready",
          states: BOT_PET_BASE_STATES.slice(2),
          progress: { done: BOT_PET_BASE_STATES.length - 2, total: BOT_PET_BASE_STATES.length - 2 },
        });
        // Two drawn, one failed, then only the missing ones.
        expect(yield* Ref.get(calls)).toBe(1 + BOT_PET_BASE_STATES.length);
        const [whole] = (yield* pets.list).custom;
        expect(whole?.states).toEqual(BOT_PET_BASE_STATES);
        expect(whole?.missing).toBeUndefined();
        const path = yield* Path.Path;
        const petsDir = BotPets.botPetsDir(yield* ServerConfig.ServerConfig, path);
        expect(yield* listTree(path.join(petsDir, ".staging"))).toEqual([]);
      }).pipe(Effect.provide(layerPets({ failOn: 3, calls })));
    },
  );

  it.effect("cancelling stops the drawing run, skips the queued job, and learns nothing", () => {
    const stopped = Deferred.makeUnsafe<void>();
    const calls = Ref.makeUnsafe(0);
    return Effect.gen(function* () {
      const pets = yield* BotPets.BotPets;
      const petId = BotPetId.make("cat");
      const drawing = yield* pets.learnMotion({ petId, motion: "zoomies" });
      const queued = yield* pets.learnMotion({ petId, motion: "begging" });
      yield* pets.jobs.pipe(
        Stream.filter((jobs) => jobs.some((job) => job.currentImage !== undefined)),
        Stream.runHead,
      );

      const cancelled = yield* pets.cancelJobs({ petId });
      expect(cancelled.map((job) => job.id).toSorted()).toEqual([drawing.id, queued.id].toSorted());
      yield* Deferred.await(stopped);
      expect(yield* pets.cancelJobs({ jobId: queued.id }).pipe(Effect.flip)).toMatchObject({
        _tag: "BotPetJobNotFoundError",
      });

      const next = yield* pets.learnMotion({ petId, motion: "stretching" });
      expect(yield* settled(pets, next.id)).toMatchObject({ status: "ready" });
      // The cancelled queued job never reached Codex.
      expect(yield* Ref.get(calls)).toBe(2);
      expect((yield* pets.list).overlays.map((overlay) => overlay.states)).toEqual([
        ["stretching"],
      ]);
      const path = yield* Path.Path;
      const petsDir = BotPets.botPetsDir(yield* ServerConfig.ServerConfig, path);
      expect((yield* listTree(path.join(petsDir, ".staging"))).length).toBe(0);
    }).pipe(Effect.provide(layerPets({ stopped, calls })));
  });
});
