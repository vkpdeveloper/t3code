import * as NodeCrypto from "@effect/platform-node/NodeCrypto";
import * as NodeServices from "@effect/platform-node/NodeServices";
import * as NodeHttpServer from "@effect/platform-node/NodeHttpServer";
import { BotId } from "@t3tools/contracts/baseSchemas";
import { type Bot, BotError } from "@t3tools/contracts/bot";
import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import { expect, it } from "@effect/vitest";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Ref from "effect/Ref";
import * as Schema from "effect/Schema";

import * as AssetSigner from "../assets/AssetSigner.ts";
import * as ServerSecretStore from "../auth/ServerSecretStore.ts";
import * as BotService from "../bots/BotService.ts";
import * as BotPets from "../bots/pets/BotPets.ts";
import * as ServerConfig from "../config.ts";
import * as McpHttpServer from "../mcp/McpHttpServer.ts";
import { BotPeerAnswerTool, BotPeerMessageTool } from "../mcp/toolkits/bots/peerTools.ts";
import * as ThreadManagement from "../orchestration-v2/ThreadManagementService.ts";
import * as PeerLinks from "./PeerLinks.ts";
import { descriptorOf, layerLinkingEnvironment, linkTo, servePeer } from "./PeerLinks.testkit.ts";
import * as PeerMcpClient from "./PeerMcpClient.ts";

// The laptop's bot asks the box's bot through a link. The box is its real /mcp behind real
// OAuth; its bots are a fake that records what reaches them.

const laptop = descriptorOf("environment-laptop", "Laptop");
const box = descriptorOf("environment-box", "Box");

const goldie = {
  id: BotId.make("bot:goldie"),
  name: "Goldie",
} as Bot;

const serveBox = (received: Ref.Ref<ReadonlyArray<string>>) =>
  servePeer(
    box,
    McpHttpServer.layerBotToolkit.pipe(
      Layer.provide(
        Layer.mock(BotService.BotService)({
          receiveRemoteMessage: (input) =>
            Ref.update(received, (seen) => [
              ...seen,
              `${input.from.name} (${input.from.machine})`,
            ]).pipe(Effect.as({ bot: goldie, requestId: "request-1" })),
          remoteAnswer: (input) =>
            input.requestId === "request-1"
              ? Effect.succeed({ text: "Welcome, Pixel!", attachments: [] })
              : Effect.fail(new BotError({ message: "No such request." })),
        }),
      ),
      Layer.provide(Layer.mock(BotPets.BotPets)({})),
      Layer.provide(Layer.mock(ThreadManagement.ThreadManagementService)({})),
      Layer.provide(AssetSigner.layer.pipe(Layer.provide(ServerSecretStore.layer))),
      Layer.provide(
        ServerConfig.layerTest(process.cwd(), { prefix: "t3-remote-bots-box-" }).pipe(
          Layer.provide(NodeServices.layer),
        ),
      ),
      Layer.provide(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer)),
    ),
  );

const ask = {
  from: "Pixel",
  to: "Goldie",
  text: "Welcome to the pet family!",
};

it.effect("a bot on a linked machine reaches a bot here only through a full-access link", () =>
  Effect.scoped(
    Effect.gen(function* () {
      const received = yield* Ref.make<ReadonlyArray<string>>([]);
      const b = yield* serveBox(received);
      yield* b.settings.updateSettings({ botsEnabled: true });
      const linking = yield* layerLinkingEnvironment(laptop).pipe(Layer.build);
      const links = Context.get(linking, PeerLinks.PeerLinks);
      const peers = Context.get(linking, PeerMcpClient.PeerMcpClient);
      const call = <T extends typeof BotPeerMessageTool | typeof BotPeerAnswerTool>(
        tool: T,
        args: Record<string, unknown>,
      ) =>
        peers.call({
          environmentId: box.environmentId,
          tool: tool.name,
          arguments: args,
          limits: { runtimeMode: "full-access", interactionMode: "default" },
          success: tool.successSchema as Schema.Decoder<T["successSchema"]["Type"]>,
        });

      // Waking a bot there runs work in full access, so a narrower link is refused there.
      yield* linkTo(links, b, "auto");
      const refused = yield* call(BotPeerMessageTool, ask).pipe(Effect.flip);
      expect(refused).toBeInstanceOf(OrchestratorMcpFailure);
      expect(refused.code).toBe("capability_denied");
      expect(refused.message).toContain("A link paired with full access is not limited this way.");
      expect(yield* Ref.get(received)).toEqual([]);

      yield* linkTo(links, b, "full-access");
      // Uploads the link did not prepare there are not its to send.
      const stolen = yield* call(BotPeerMessageTool, {
        ...ask,
        files: [
          {
            type: "file",
            id: "pending-elsewhere",
            name: "x.txt",
            mimeType: "text/plain",
            sizeBytes: 1,
          },
        ],
      }).pipe(Effect.flip);
      expect(stolen).toMatchObject({
        code: "invalid_request",
        message: "Files must be pending uploads this link prepared.",
      });

      expect(yield* call(BotPeerMessageTool, ask)).toEqual({
        requestId: "request-1",
        deliveredTo: "Goldie",
      });
      // The sender's machine is the link's own name there, not anything the caller claims.
      expect(yield* Ref.get(received)).toEqual(["Pixel (Laptop)"]);
      expect(yield* call(BotPeerAnswerTool, { requestId: "request-1", timeoutMs: 1 })).toEqual({
        status: "answered",
        text: "Welcome, Pixel!",
        files: [],
      });
    }),
  ).pipe(Effect.provide(NodeHttpServer.layerTest)),
);
