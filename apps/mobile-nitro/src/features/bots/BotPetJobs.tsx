import { useAtomValue } from "@effect/atom-react";
import {
  botPetDrawFailureMessage,
  botPetDrawnWithLabel,
  botPetJobLines,
  botPetJobMotions,
} from "@t3tools/client-runtime/botPetJobs";
import { toServerClock } from "@t3tools/client-runtime/clock";
import { formatCompactRelativeTime } from "@t3tools/client-runtime/relative-time";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_PET_FINISHED_JOB_LISTED_MS,
  type BotPetJob,
  botPetJobsForPet,
  canRetryBotPetJob,
  isBotPetJobActive,
  isBotPetJobCancellable,
} from "@t3tools/contracts/botPets";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { themeColorWithAlpha } from "@t3tools/shared/mobileTheme";
import { msg } from "gt-i18n";
import { useState } from "react";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { botPetEnvironment } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { Button } from "../../ui/Button.tsx";
import { ContextMenu } from "../../ui/ContextMenu.tsx";
import { useAppearanceTypography } from "../../ui/fonts.ts";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { copyText } from "../../ui/uikit.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotFormChip } from "./BotFormChip.tsx";
import { useBotEnvironments } from "./botPresence.ts";
import { petJobProgressMessage, petJobSummary } from "./petCopy.ts";
import { useBotPetList } from "./petSprites.ts";

const EMPTY_JOBS: ReadonlyArray<BotPetJob> = [];

// The server keeps finished jobs; hiding one is this device's choice, so it lives here.
const dismissedPetJobsAtom = Atom.make<ReadonlyArray<string>>([]).pipe(
  Atom.keepAlive,
  Atom.withLabel("nitro:bot-pet-jobs-dismissed"),
);

const dismissPetJob = (jobId: string) =>
  appAtomRegistry.set(dismissedPetJobsAtom, [...appAtomRegistry.get(dismissedPetJobsAtom), jobId]);

export function useAllPetJobs(environmentId: EnvironmentId) {
  return AsyncResult.getOrElse(
    useAtomValue(botPetEnvironment.jobs({ environmentId, input: {} })),
    () => EMPTY_JOBS,
  );
}

/** A bot's pet jobs from the server, whoever started them, minus the finished ones dismissed. */
export function useBotPetJobs(environmentId: EnvironmentId, petId: string) {
  const jobs = useAllPetJobs(environmentId);
  const dismissed = useAtomValue(dismissedPetJobsAtom);
  const [openedAt] = useState(() => Date.now());
  return botPetJobsForPet(jobs, petId, openedAt - BOT_PET_FINISHED_JOB_LISTED_MS).filter(
    (job) => !dismissed.includes(job.id),
  );
}

/** The machine drawing a job and, while it draws, for how long. Null until the name is known. */
export function PetJobMachine(props: {
  readonly environmentId: EnvironmentId;
  readonly job: BotPetJob;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const nowMs = useNowMinuteMs();
  const machine = useBotEnvironments().find(
    (candidate) => candidate.environmentId === props.environmentId,
  )?.label;
  const { job } = props;
  if (machine === undefined) return null;
  const drawing = job.status === "generating" || job.status === "processing";
  return (
    <Text fontSize={size("caption")} color={theme.muted} numberOfLines={1}>
      {drawing && job.startedAt !== undefined
        ? m(
            msg`${{ machine }} · drawing for ${{ time: formatCompactRelativeTime(job.startedAt, m, nowMs) }}`,
          )
        : machine}
    </Text>
  );
}

/**
 * One segment per image: drawn ones filled, the one drawing half filled, so the bar moves as soon
 * as drawing starts. Never animates.
 */
export function PetDrawingBar(props: { readonly job: BotPetJob }) {
  const m = useMessages();
  const theme = useTheme();
  const { job } = props;
  const segments = botPetJobMotions(job, m) ?? [
    {
      state: job.label,
      status:
        job.status === "ready" || job.status === "processing"
          ? "drawn"
          : job.status === "generating"
            ? "drawing"
            : "waiting",
    },
  ];
  return (
    <View layout={{ flexDirection: "row", gap: 2, height: 6 }}>
      {segments.map((segment) => (
        <View
          key={segment.state}
          layout={{ flex: 1, height: 6 }}
          style={{
            background:
              segment.status === "drawn"
                ? theme.primary
                : segment.status === "drawing"
                  ? themeColorWithAlpha(theme.primary, 0.45)
                  : themeColorWithAlpha(theme.foreground, 0.1),
            cornerRadius: 3,
          }}
        />
      ))}
    </View>
  );
}

/** Every job the bot's pet has, with how far it got, and a way to stop, retry or dismiss it. */
export function BotPetJobs(props: {
  readonly environmentId: EnvironmentId;
  readonly petId: string;
}) {
  const theme = useTheme();
  const jobs = useBotPetJobs(props.environmentId, props.petId);
  if (jobs.length === 0) return null;
  return (
    <View
      layout={{ gap: rem(1), padding: rem(1) }}
      style={{ background: theme.groupedCard, cornerRadius: 24 }}
    >
      {jobs.map((job) => (
        <PetJobRow key={job.id} environmentId={props.environmentId} job={job} />
      ))}
    </View>
  );
}

function PetJobRow(props: { readonly environmentId: EnvironmentId; readonly job: BotPetJob }) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const { monoFont } = useAppearanceTypography();
  const { environmentId, job } = props;
  const list = useBotPetList(environmentId);
  const canCancel = useAtomValue(botPetEnvironment.cancelJob.permissionAtom(environmentId));
  const canLearn = useAtomValue(botPetEnvironment.learnMotion.permissionAtom(environmentId));
  const allJobs = useAllPetJobs(environmentId);
  // Elapsed times count whole minutes, so the row updates once a minute at most.
  const nowMs = toServerClock(environmentId, useNowMinuteMs());
  const [detailOpen, setDetailOpen] = useState(false);
  const lines = botPetJobLines(job, allJobs, nowMs, m);
  const motions = job.status === "ready" ? null : botPetJobMotions(job, m);
  const { failureDetail } = job;
  // A new pet draws only the motions it is missing.
  const retry = async () => {
    const result =
      job.kind === "create-pet"
        ? await runAtomCommand(appAtomRegistry, botPetEnvironment.drawMissing, {
            environmentId,
            input: { petId: job.petId },
          })
        : await runAtomCommand(appAtomRegistry, botPetEnvironment.learnMotion, {
            environmentId,
            input: { petId: job.petId, motion: job.label },
          });
    if (result._tag === "Success") dismissPetJob(job.id);
    else alertBotFailure(m(msg("Could not start drawing again")), result, m);
  };
  const cancel = async () => {
    const result = await runAtomCommand(appAtomRegistry, botPetEnvironment.cancelJob, {
      environmentId,
      input: { jobId: job.id },
    });
    alertBotFailure(m(msg("Could not stop drawing")), result, m);
  };
  return (
    <View layout={{ gap: 8 }}>
      <Text fontSize={size("body")} fontWeight="medium" color={theme.foreground}>
        {m(petJobSummary(job))}
      </Text>
      {job.status === "failed" ? (
        <Text fontSize={size("footnote")} color={theme.danger} numberOfLines={0}>
          {botPetDrawFailureMessage(job, m) ?? m(petJobProgressMessage(job))}
        </Text>
      ) : null}
      {lines.map((line) => (
        <Text key={line} fontSize={size("footnote")} color={theme.muted} numberOfLines={0}>
          {line}
        </Text>
      ))}
      {job.kind === "create-pet" && isBotPetJobActive(job) ? <PetDrawingBar job={job} /> : null}
      {motions === null ? null : (
        <View layout={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
          {motions.map((motion) => (
            <BotFormChip
              key={motion.state}
              small
              label={motion.label}
              selected={motion.status === "drawing"}
              {...(motion.status === "drawn" ? { icon: "checkmark" } : {})}
            />
          ))}
        </View>
      )}
      {job.drawnWith === undefined ? null : (
        <Text fontSize={size("caption")} color={theme.muted} numberOfLines={1}>
          {botPetDrawnWithLabel(job.drawnWith, m)}
        </Text>
      )}
      {failureDetail === undefined ? null : (
        <View layout={{ gap: 4 }}>
          <Pressable
            onPress={() => setDetailOpen(!detailOpen)}
            layout={{ alignSelf: "flex-start", minHeight: 28, justifyContent: "center" }}
          >
            <Text fontSize={size("caption")} color={theme.muted}>
              {detailOpen
                ? m(msg({ context: "a failed drawing's error output" })`Hide details`)
                : m(msg({ context: "a failed drawing's error output" })`Details`)}
            </Text>
          </Pressable>
          {detailOpen ? (
            // Nitro's Text cannot be selected, so a long press copies the output instead.
            <ContextMenu
              items={[{ id: "copy", title: m(msg("Copy")), systemImage: "doc.on.doc" }]}
              onSelect={() => copyText(failureDetail)}
            >
              <Text
                {...(monoFont === undefined ? {} : { font: monoFont })}
                fontSize={size("caption")}
                color={theme.muted}
                numberOfLines={0}
              >
                {failureDetail}
              </Text>
            </ContextMenu>
          ) : null}
        </View>
      )}
      <View layout={{ flexDirection: "row", gap: 8 }}>
        {canCancel && isBotPetJobCancellable(job) ? (
          <Button
            label={m(msg({ context: "stop a pet drawing" })`Cancel`)}
            compact
            onPress={() => void cancel()}
          />
        ) : null}
        {canLearn && canRetryBotPetJob(job, list) ? (
          <Button label={m(msg("Try again"))} compact onPress={() => void retry()} />
        ) : null}
        {isBotPetJobActive(job) ? null : (
          <Button
            label={m(msg("Dismiss"))}
            tone="text"
            compact
            onPress={() => dismissPetJob(job.id)}
          />
        )}
      </View>
    </View>
  );
}
