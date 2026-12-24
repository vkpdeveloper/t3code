import { MACHINE_SYMBOLS } from "@t3tools/client-runtime/machine-symbols";
import { RegistryContext, useAtomValue } from "@effect/atom-react";
import {
  linkBatchBlockLabel,
  linkBatchCandidates,
  linkBatchFailureLabel,
  type LinkBatchOutcome,
  linkBatchSummary,
  linkListState,
  runLinkBatch,
} from "@t3tools/client-runtime/link-batch";
import { offersLinkedEnvironments } from "@t3tools/client-runtime/link-request";
import { runAtomCommand, squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import { AuthAccessWriteScope, type AuthMcpClientAccess } from "@t3tools/contracts/auth";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { T3UIKit } from "app-t3uikit";
import * as Cause from "effect/Cause";
import * as Result from "effect/Result";
import { msg, n, part, plural } from "gt-i18n";
import { useMemo, useRef, useState } from "react";
import { renderRoot, Text, View, ViewController } from "nitro-ui-renderer";

import { m as mNow, useMessages } from "../../i18n/messages.ts";
import { environmentPresentations } from "../../state/environments.ts";
import {
  mintPairingCodeOn,
  peerLinkEnvironment,
  useLinkableMachines,
} from "../../state/peerLinks.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { environmentSession, sessionHasScope } from "../../state/server.ts";
import { environmentServerConfigsAtom } from "../../state/threadList.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useTheme } from "../../ui/theme.ts";
import { ChoiceRow } from "../settings/controls.tsx";
import { LINK_ACCESS_CHOICES } from "../thread/LinkRequestCard.tsx";

const NO_MACHINES: ReadonlySet<EnvironmentId> = new Set();
const NO_OUTCOMES: ReadonlyMap<EnvironmentId, LinkBatchOutcome> = new Map();

/** Offers a batch link from `environmentId` once this app has two other machines saved. */
export function LinkSeveralEnvironmentsAction(props: {
  readonly environmentId: EnvironmentId;
  readonly environmentLabel: string;
}) {
  const m = useMessages();
  const canLink = useAtomValue(peerLinkEnvironment.link.permissionAtom(props.environmentId));
  const offers = useAtomValue(environmentServerConfigsAtom, (configs) =>
    offersLinkedEnvironments(configs.get(props.environmentId)),
  );
  const otherMachines = useAtomValue(
    environmentPresentations.presentationsAtom,
    (presentations) => presentations.size - 1,
  );
  if (!canLink || !offers || otherMachines < 2) return null;
  return (
    <View layout={{ paddingTop: 12 }}>
      <Button
        label={m(msg`Link several machines to ${{ environment: props.environmentLabel }}…`)}
        onPress={() => openLinkSeveralSheet(props.environmentId)}
        fullWidth
      />
    </View>
  );
}

// One native sheet, reused; `session` keys each opening so it starts with fresh choices.
const sheetTargetAtom = Atom.make<{
  readonly environmentId: EnvironmentId;
  readonly session: number;
} | null>(null).pipe(Atom.keepAlive);
let sheet: ViewController | undefined;
let native: T3UIKit | undefined;
let sessions = 0;
const uikit = () => (native ??= new T3UIKit());

function openLinkSeveralSheet(environmentId: EnvironmentId) {
  const session = ++sessions;
  appAtomRegistry.set(sheetTargetAtom, { environmentId, session });
  if (sheet === undefined) {
    sheet = new ViewController();
    renderRoot(
      <RegistryContext.Provider value={appAtomRegistry}>
        <LinkSeveralSheetContent />
      </RegistryContext.Provider>,
      sheet,
    );
  }
  uikit().presentSheet(
    sheet,
    mNow(msg("Link several environments")),
    "",
    () => {},
    () => {
      if (appAtomRegistry.get(sheetTargetAtom)?.session === session) {
        appAtomRegistry.set(sheetTargetAtom, null);
      }
    },
  );
}

function closeLinkSeveralSheet(session: number) {
  if (appAtomRegistry.get(sheetTargetAtom)?.session !== session) return;
  appAtomRegistry.set(sheetTargetAtom, null);
  uikit().dismissSheet();
}

function LinkSeveralSheetContent() {
  const target = useAtomValue(sheetTargetAtom);
  return target === null ? null : (
    <LinkSeveralSheet
      key={target.session}
      environmentId={target.environmentId}
      onClose={() => closeLinkSeveralSheet(target.session)}
    />
  );
}

/** The machines among `ids` where this client's session may create pairing codes. */
function useWritableEnvironments(ids: ReadonlyArray<EnvironmentId>): ReadonlySet<EnvironmentId> {
  const key = ids.join("\n");
  const atom = useMemo(
    () =>
      Atom.make((get) => {
        const writable = new Set<EnvironmentId>();
        for (const id of key.split("\n")) {
          if (id.length === 0) continue;
          const environmentId = id as EnvironmentId;
          const session = get(environmentSession.sessionStateAtom(environmentId));
          if (sessionHasScope(session, AuthAccessWriteScope)) {
            writable.add(environmentId);
          }
        }
        return writable;
      }),
    // Keyed by the ids' contents: the machine list is rebuilt on every render.
    [key],
  );
  return useAtomValue(atom);
}

function errorText(cause: Cause.Cause<unknown>): string {
  if (Cause.hasInterruptsOnly(cause))
    return mNow(msg("The connection dropped before this finished."));
  const error = Cause.squash(cause);
  return error instanceof Error && error.message.trim().length > 0
    ? error.message
    : mNow(msg("The environment request failed."));
}

/**
 * apps/mobile's LinkSeveralSheet. Each pairing code is minted on its machine and passed straight
 * to the linking environment; none is ever held in state, shown, or logged.
 */
function LinkSeveralSheet(props: {
  readonly environmentId: EnvironmentId;
  readonly onClose: () => void;
}) {
  const theme = useTheme();
  const m = useMessages();
  const machines = useLinkableMachines(props.environmentId, true);
  // The same shared list `useLinkableMachines` reads `linked` from.
  const listAtom = peerLinkEnvironment.list({ environmentId: props.environmentId, input: {} });
  const links = useAtomValue(listAtom);
  const linksError = links._tag === "Failure" ? errorText(links.cause) : null;
  const linksState = linkListState({
    data: AsyncResult.getOrElse(links, () => null),
    error: linksError,
  });
  const refreshLinks = () => appAtomRegistry.refresh(listAtom);
  const writable = useWritableEnvironments(machines.map((machine) => machine.environmentId));
  const [selected, setSelected] = useState(NO_MACHINES);
  const [access, setAccess] = useState<AuthMcpClientAccess>("approval-required");
  const [outcomes, setOutcomes] = useState(NO_OUTCOMES);
  const [linking, setLinking] = useState(NO_MACHINES);
  // Two taps can both run before a re-render; this guard is synchronous.
  const inFlight = useRef(false);
  const candidates = linkBatchCandidates(machines, writable, linksState);
  const selectable = candidates.flatMap(({ machine, blocked }) =>
    blocked === null && outcomes.get(machine.environmentId)?.kind !== "linked" ? [machine] : [],
  );
  const chosen = selectable.filter((machine) => selected.has(machine.environmentId));
  const busy = linking.size > 0;
  const summary = linkBatchSummary(outcomes);
  const allChosen = selectable.length > 0 && chosen.length === selectable.length;

  const toggle = (id: EnvironmentId) =>
    setSelected((current) => {
      const next = new Set(current);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const submit = async () => {
    if (inFlight.current || chosen.length === 0) return;
    inFlight.current = true;
    setLinking(new Set(chosen.map((machine) => machine.environmentId)));
    const results = await runLinkBatch({
      machines: chosen,
      access,
      mint: mintPairingCodeOn,
      link: async (input) => {
        const result = await runAtomCommand(
          appAtomRegistry,
          peerLinkEnvironment.linkInBatch,
          { environmentId: props.environmentId, input },
          // The failure cause holds the request, and with it the code; keep it out of the console.
          { reportFailure: false, reportDefect: false },
        );
        return result._tag === "Success"
          ? Result.succeed(result.value)
          : Result.fail(squashAtomCommandFailure(result));
      },
      refreshLinks,
      onOutcome: (id, outcome) => {
        setOutcomes((current) => new Map(current).set(id, outcome));
        setLinking((current) => {
          const next = new Set(current);
          next.delete(id);
          return next;
        });
      },
    });
    inFlight.current = false;
    setLinking(NO_MACHINES);
    // What failed stays picked, so linking again retries only those.
    setSelected(new Set(linkBatchSummary(results).failed));
  };

  return (
    <ScrollPage
      gap={20}
      paddingTop={20}
      paddingBottom={20}
      paddingHorizontal={20}
      background={theme.sheet}
    >
      <Text fontSize={14} lineHeight={20} color={theme.muted}>
        {m(
          msg(
            "Agents here can then launch, message and wait on threads on each machine you pick. Each appears under Authorized clients in that machine's Sharing & access, where it can be revoked.",
          ),
        )}
      </Text>
      {candidates.length === 0 ? (
        <Text fontSize={14} lineHeight={20} color={theme.muted}>
          {m(msg("This app knows no other machines. Add them under Environments first."))}
        </Text>
      ) : (
        <>
          {linksState === "loading" ? (
            <Text key="links-loading" fontSize={14} lineHeight={20} color={theme.muted}>
              {m(msg("Checking which machines are already linked…"))}
            </Text>
          ) : linksState === "failed" ? (
            <View key="links-failed" layout={{ gap: 8 }}>
              <Text fontSize={14} lineHeight={20} color={theme.danger}>
                {m(
                  msg`Could not check which machines are already linked, so none can be picked: ${{ error: linksError ?? "" }}`,
                )}
              </Text>
              <Button
                label={m(msg("Retry"))}
                compact
                disabled={links.waiting}
                onPress={refreshLinks}
              />
            </View>
          ) : null}
          <GroupedSection key="machines" title={m(msg("Machines"))}>
            {candidates.map(({ machine, blocked }) => {
              const id = machine.environmentId;
              const outcome = outcomes.get(id);
              const available = blocked === null && outcome?.kind !== "linked";
              const checked = available && selected.has(id);
              const status = linking.has(id)
                ? m(msg("Linking…"))
                : outcome?.kind === "linked"
                  ? m(msg({ context: "status of a machine that was just linked" })`Linked`)
                  : outcome?.kind === "failed"
                    ? `${linkBatchFailureLabel(outcome.failure, m)}${outcome.detail === null ? "" : `: ${outcome.detail}`}`
                    : blocked === null
                      ? null
                      : linkBatchBlockLabel(blocked, m);
              const inert = busy || !available;
              return (
                <Pressable
                  key={id}
                  onPress={() => {
                    if (!inert) toggle(id);
                  }}
                  layout={{
                    flexDirection: "row",
                    alignItems: "center",
                    gap: 12,
                    minHeight: 56,
                    paddingLeft: 18,
                    paddingRight: 18,
                    paddingTop: 10,
                    paddingBottom: 10,
                  }}
                >
                  <Icon name={MACHINE_SYMBOLS[machine.machine]} size={18} color={theme.secondary} />
                  <View layout={{ flex: 1, gap: 2 }}>
                    <Text
                      fontSize={17}
                      color={available ? theme.foreground : theme.secondary}
                      numberOfLines={1}
                    >
                      {machine.label}
                    </Text>
                    {status === null ? null : (
                      <Text
                        fontSize={14}
                        color={outcome?.kind === "failed" ? theme.danger : theme.secondary}
                        numberOfLines={0}
                      >
                        {status}
                      </Text>
                    )}
                  </View>
                  {checked ? <Icon name="checkmark" size={18} color={theme.primary} /> : null}
                </Pressable>
              );
            })}
          </GroupedSection>
          <Button
            key="select-all"
            label={allChosen ? m(msg("Select none")) : m(msg("Select all"))}
            tone="text"
            compact
            disabled={busy || selectable.length === 0}
            onPress={() =>
              setSelected(
                allChosen
                  ? NO_MACHINES
                  : new Set(selectable.map((machine) => machine.environmentId)),
              )
            }
          />
        </>
      )}
      <GroupedSection title={m(msg("What agents here may do there"))}>
        {LINK_ACCESS_CHOICES.map((choice) => (
          <ChoiceRow
            key={choice.access}
            title={m(choice.label)}
            description={m(choice.description)}
            selected={choice.access === access}
            disabled={busy}
            onPress={() => setAccess(choice.access)}
          />
        ))}
      </GroupedSection>
      {outcomes.size > 0 && !busy ? (
        <Text fontSize={14} lineHeight={20} color={theme.muted}>
          {summary.failed.length === 0
            ? m(
                msg`${plural(
                  { linked: summary.linked },
                  {
                    one: part`Linked ${n} machine.`,
                    other: part`Linked ${n} machines.`,
                  },
                )}`,
              )
            : m(
                msg`Linked ${{ linked: summary.linked }} of ${{ total: outcomes.size }}. The ones that failed stay selected, so you can try them again.`,
              )}
        </Text>
      ) : null}
      <View layout={{ gap: 8 }}>
        <Button
          label={
            busy
              ? m(msg("Linking…"))
              : m(
                  msg`${plural(
                    { count: chosen.length },
                    {
                      one: part`Link ${n} machine`,
                      other: part`Link ${n} machines`,
                    },
                  )}`,
                )
          }
          tone="primary"
          fullWidth
          disabled={busy || chosen.length === 0}
          onPress={() => void submit()}
        />
        <Button
          label={outcomes.size > 0 ? m(msg("Done")) : m(msg("Cancel"))}
          tone="secondary"
          fullWidth
          disabled={busy}
          onPress={props.onClose}
        />
      </View>
    </ScrollPage>
  );
}
