import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { HtmlPreviewColor } from "@t3tools/contracts/preview";
import { WS_METHODS } from "@t3tools/contracts/rpc";
import type { HtmlRenderTheme } from "@t3tools/shared/htmlRender";
import * as Schema from "effect/Schema";
import * as Stream from "effect/Stream";
import * as Atom from "effect/reactivity/Atom";

import type { EnvironmentRegistry } from "../connection/registry.ts";
import {
  createAtomCommandScheduler,
  createEnvironmentRpcCommand,
  createEnvironmentRpcQueryAtomFamily,
  createEnvironmentRpcSubscriptionAtomFamily,
} from "./runtime.ts";

const idleHtmlPreviewTheme = Atom.make(null);
const isHtmlPreviewColor = Schema.is(HtmlPreviewColor);

export function createPreviewEnvironmentAtoms<R, E>(
  runtime: Atom.AtomRuntime<EnvironmentRegistry | R, E>,
) {
  const lifecycleScheduler = createAtomCommandScheduler();
  const statusScheduler = createAtomCommandScheduler();
  const htmlPreviewTheme = createEnvironmentRpcSubscriptionAtomFamily(runtime, {
    label: "environment-data:preview:html-theme",
    tag: WS_METHODS.subscribeHtmlPreviewTheme,
    idleTtlMs: 0,
  });
  const lifecycleConcurrency = {
    mode: "serial" as const,
    key: ({ environmentId, input }: { environmentId: string; input: { threadId: string } }) =>
      JSON.stringify([environmentId, input.threadId]),
  };
  return {
    htmlPreviewTheme: (ref: ScopedThreadRef | null, theme: HtmlRenderTheme) =>
      ref === null
        ? idleHtmlPreviewTheme
        : htmlPreviewTheme({
            environmentId: ref.environmentId,
            input: {
              threadId: ref.threadId,
              theme: {
                appearance: theme.appearance,
                colors: Object.fromEntries(
                  Object.entries(theme.variables).filter(([, value]) => isHtmlPreviewColor(value)),
                ),
              },
            },
          }),
    list: createEnvironmentRpcQueryAtomFamily(runtime, {
      label: "environment-data:preview:list",
      tag: WS_METHODS.previewList,
      // Web's `previewSessionSyncAtom` and mobile/Nitro's `threadPreviewTabsAtom` keep this mounted
      // while live preview events keep state current.
      idleTtlMs: 0,
      staleTimeMs: 5 * 60_000,
    }),
    events: createEnvironmentRpcSubscriptionAtomFamily(runtime, {
      label: "environment-data:preview:events",
      tag: WS_METHODS.subscribePreviewEvents,
      // Stream atoms publish only the last value per chunk; every preview event must arrive.
      transform: (stream) => stream.pipe(Stream.rechunk(1)),
    }),
    discoveredServers: createEnvironmentRpcSubscriptionAtomFamily(runtime, {
      label: "environment-data:preview:discovered-servers",
      tag: WS_METHODS.subscribeDiscoveredLocalServers,
      // Configured URLs are part of this atom's key. Dispose immediately so
      // unmounted projects stop contributing probe candidates on the server.
      idleTtlMs: 0,
    }),
    open: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:open",
      tag: WS_METHODS.previewOpen,
      scheduler: lifecycleScheduler,
      concurrency: lifecycleConcurrency,
    }),
    resize: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:resize",
      tag: WS_METHODS.previewResize,
      scheduler: lifecycleScheduler,
      concurrency: lifecycleConcurrency,
    }),
    adjust: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:adjust",
      tag: WS_METHODS.previewAdjust,
      scheduler: lifecycleScheduler,
      concurrency: lifecycleConcurrency,
    }),
    close: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:close",
      tag: WS_METHODS.previewClose,
      scheduler: lifecycleScheduler,
      concurrency: lifecycleConcurrency,
    }),
    // Setup polls while open, so a newly loaded extension shows by itself.
    browserUseStatus: createEnvironmentRpcQueryAtomFamily(runtime, {
      label: "environment-data:preview:browser-use-status",
      tag: WS_METHODS.browserUseStatus,
      idleTtlMs: 0,
      refreshIntervalMs: 2_000,
    }),
    browserUseOpenExtensions: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:browser-use-open-extensions",
      tag: WS_METHODS.browserUseOpenExtensions,
    }),
    browserUseCheck: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:browser-use-check",
      tag: WS_METHODS.browserUseCheck,
    }),
    computerUseStatus: createEnvironmentRpcQueryAtomFamily(runtime, {
      label: "environment-data:preview:computer-use-status",
      tag: WS_METHODS.computerUseStatus,
      idleTtlMs: 0,
    }),
    // Setup polls while open, so an install or a grant in System Settings shows without a click.
    computerUseSetupStatus: createEnvironmentRpcQueryAtomFamily(runtime, {
      label: "environment-data:preview:computer-use-setup-status",
      tag: WS_METHODS.computerUseStatus,
      idleTtlMs: 0,
      refreshIntervalMs: 2_000,
    }),
    computerUseInstall: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:computer-use-install",
      tag: WS_METHODS.computerUseInstall,
    }),
    computerUseAllow: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:computer-use-allow",
      tag: WS_METHODS.computerUseAllow,
    }),
    computerUseCheck: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:computer-use-check",
      tag: WS_METHODS.computerUseCheck,
    }),
    clearProfile: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:clear-profile",
      tag: WS_METHODS.previewClearProfile,
    }),
    reportProfiles: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:report-profiles",
      tag: WS_METHODS.previewReportProfiles,
      concurrency: { mode: "latest", key: ({ environmentId }) => environmentId },
    }),
    stopLocalServer: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:stop-local-server",
      tag: WS_METHODS.previewStopLocalServer,
    }),
    reportStatus: createEnvironmentRpcCommand(runtime, {
      label: "environment-data:preview:report-status",
      tag: WS_METHODS.previewReportStatus,
      scheduler: statusScheduler,
      concurrency: {
        mode: "latest",
        key: ({ environmentId, input }) =>
          JSON.stringify([environmentId, input.threadId, input.tabId]),
      },
    }),
  };
}
