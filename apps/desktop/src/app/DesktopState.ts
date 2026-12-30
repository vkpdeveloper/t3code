import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Ref from "effect/Ref";
import * as SubscriptionRef from "effect/SubscriptionRef";
import type { DatabaseMigrationProgress } from "@t3tools/contracts/server";

import type { BackendStartupFailure } from "../backend/DesktopBackendManager.ts";

/** Startup health of the primary local backend, read by the startup recovery window. */
export type PrimaryBackendStartup =
  | { readonly _tag: "Starting" }
  | { readonly _tag: "Ready" }
  | ({ readonly _tag: "Failing" } & BackendStartupFailure);

export class DesktopState extends Context.Service<
  DesktopState,
  {
    readonly backendReady: Ref.Ref<boolean>;
    readonly quitting: Ref.Ref<boolean>;
    // A plain quit destroyed every window and waits on shutdown; no restart or install owns the exit.
    readonly quitClosedWindows: Ref.Ref<boolean>;
    // Set by DesktopUpdates.configure, which runs before the first backend start.
    readonly canInstallUpdates: Ref.Ref<boolean>;
    /** True only while keepRunningInTray is on and a tray icon exists. */
    readonly closeToTray: Ref.Ref<boolean>;
    /** Set by DesktopTray, which depends on the window that runs this before it hides on Linux. */
    readonly restoreTrayIcon: Ref.Ref<Effect.Effect<void>>;
    readonly primaryBackendStartup: SubscriptionRef.SubscriptionRef<PrimaryBackendStartup>;
    readonly databaseMigrationProgress: Ref.Ref<DatabaseMigrationProgress | null>;
    /** The desktop pet is out; closing the app window then only hides it, so the pet lives on. */
    readonly petOut: Ref.Ref<boolean>;
    /** Drift's shortcut is registered; closing the app window then only hides it, so Drift keeps listening for it. */
    readonly driftOn: Ref.Ref<boolean>;
  }
>()("@t3tools/desktop/app/DesktopState") {}

const make = Effect.all({
  backendReady: Ref.make(false),
  quitting: Ref.make(false),
  quitClosedWindows: Ref.make(false),
  canInstallUpdates: Ref.make(false),
  closeToTray: Ref.make(false),
  restoreTrayIcon: Ref.make<Effect.Effect<void>>(Effect.void),
  primaryBackendStartup: SubscriptionRef.make<PrimaryBackendStartup>({ _tag: "Starting" }),
  databaseMigrationProgress: Ref.make<DatabaseMigrationProgress | null>(null),
  petOut: Ref.make(false),
  driftOn: Ref.make(false),
});

export const layer = Layer.effect(DesktopState, make);
