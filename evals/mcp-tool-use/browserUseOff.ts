/**
 * What T3's real Browser Use handler tells an agent whose thread lacks the `browser-use`
 * capability, read once by calling it. It fails before it reaches the browser, so its services are
 * empty mocks.
 */
import { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { ProviderInstanceId } from "@t3tools/contracts/providerInstance";
import * as McpSchema from "effect/ai/McpSchema";
// oxlint-disable-next-line t3code/no-raw-mcp-registration -- the eval calls the tool McpHttpServer registered and registers none.
import * as McpServer from "effect/ai/McpServer";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";

import * as BrowserUse from "../../apps/server/src/browserUse/BrowserUse.ts";
import * as McpHttpServer from "../../apps/server/src/mcp/McpHttpServer.ts";
import * as McpInvocationContext from "../../apps/server/src/mcp/McpInvocationContext.ts";
import * as BrowserUseHandlers from "../../apps/server/src/mcp/toolkits/browserUse/handlers.ts";
import { BrowserUseStandardToolkit } from "../../apps/server/src/mcp/toolkits/browserUse/tools.ts";
import * as ThreadManagementService from "../../apps/server/src/orchestration-v2/ThreadManagementService.ts";

const readOffMessage = Effect.gen(function* () {
  const context = yield* Layer.build(
    McpHttpServer.toolkitRegistration(
      BrowserUseStandardToolkit,
      BrowserUseHandlers.layerStandard,
    ).pipe(
      Layer.provideMerge(McpHttpServer.layerInProcessMcpServer),
      Layer.provide(Layer.mock(BrowserUse.BrowserUse)({})),
      Layer.provide(Layer.mock(ThreadManagementService.ThreadManagementService)({})),
    ),
  );
  type Entry = Parameters<McpServer.McpServer["Service"]["addTool"]>[0];
  // The registry keeps each tool's handler; its public type lists only definitions.
  const tools = Context.get(context, McpServer.McpServer).tools as ReadonlyArray<Entry>;
  const entry = tools.find((tool) => tool.tool.name === "browser_use_tabs");
  if (entry === undefined) return yield* Effect.die(new Error("T3 has no browser_use_tabs."));
  const result = yield* entry.handle({}).pipe(
    Effect.provideService(McpInvocationContext.McpInvocationContext, {
      environmentId: EnvironmentId.make("00000000-0000-4000-8000-0000000000e0"),
      requestNamespace: "mcp-tool-use-eval",
      thread: {
        threadId: ThreadId.make("mcp-tool-use-eval"),
        providerSessionId: "mcp-tool-use-eval",
        providerInstanceId: ProviderInstanceId.make("claudeAgent"),
      },
      client: undefined,
      capabilities: new Set<McpInvocationContext.McpCapability>(["orchestration"]),
      issuedAt: 0,
    }),
    Effect.provideService(
      McpSchema.McpRequestContext,
      McpSchema.McpRequestContext.of({
        clientId: 0,
        protocolVersion: "2025-06-18",
        clientCapabilities: {},
      }),
    ),
  );
  if (!("content" in result) || result.isError !== true)
    return yield* Effect.die(new Error("browser_use_tabs worked without Browser Use."));
  return result.content.flatMap((part) => (part.type === "text" ? [part.text] : [])).join("\n");
}).pipe(Effect.scoped);

export const browserUseOffMessage = Effect.runSync(Effect.cached(readOffMessage));
