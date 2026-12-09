import { scopeProjectRef } from "@t3tools/client-runtime/environment";
import {
  AuthOrchestrationOperateScope,
  type EnvironmentId,
  type IssueDetail,
  type IssueRef,
} from "@t3tools/contracts";
import { useGT } from "gt-react";
import { MessageSquarePlusIcon } from "lucide-react";

import { useNewThreadHandler } from "~/hooks/useHandleNewThread";
import { useProjects } from "~/state/entities";
import { useEnvironmentScope } from "~/state/session";

import { Button } from "../ui/button";
import { Menu, MenuGroup, MenuGroupLabel, MenuItem, MenuPopup, MenuTrigger } from "../ui/menu";
import { linkIssueOnFirstSend } from "./pendingThreadIssueLinks";

/** What the new thread's composer opens with; the agent reads the rest with `read_issue`. */
function issuePrompt(issue: Pick<IssueDetail, "displayKey" | "title" | "url">) {
  // oxlint-disable-next-line t3code/no-untranslated-copy -- prompt sent to the agent
  return `Work on ${issue.displayKey}: ${issue.title}\n${issue.url}\n\nRead the full issue with read_issue first, including its images and attachments.`;
}

/**
 * Opens a new thread in a chosen project with the issue in its composer, and links the issue
 * once the first message creates the thread.
 */
export function IssueStartThreadMenu({
  environmentId,
  reference,
  issue,
}: {
  environmentId: EnvironmentId;
  reference: IssueRef & { readonly host: string };
  issue: Pick<IssueDetail, "displayKey" | "title" | "url">;
}) {
  const gt = useGT();
  const newThread = useNewThreadHandler();
  const canOperate = useEnvironmentScope(environmentId, AuthOrchestrationOperateScope);
  const projects = useProjects()
    .filter((project) => project.environmentId === environmentId && project.isScratch !== true)
    // The project the issue is read through is the likeliest place to work on it.
    .toSorted(
      (a, b) =>
        Number(b.id === reference.projectId) - Number(a.id === reference.projectId) ||
        a.title.localeCompare(b.title),
    );
  if (!canOperate || projects.length === 0) return null;

  const start = async (projectId: (typeof projects)[number]["id"]) => {
    const opened = await newThread(scopeProjectRef(environmentId, projectId), {
      prompt: issuePrompt(issue),
    }).catch(() => null);
    if (opened === null) return;
    linkIssueOnFirstSend({
      environmentId,
      input: {
        threadId: opened.threadId,
        tracker: reference.tracker,
        host: reference.host,
        scope: reference.scope,
        key: reference.key,
        projectId: reference.projectId,
        url: issue.url,
        displayKey: issue.displayKey,
        title: issue.title,
        source: "manual",
      },
    });
  };

  return (
    <Menu>
      <MenuTrigger
        render={
          <Button size="xs" variant="outline" aria-label={gt`Start a thread on this issue`} />
        }
      >
        <MessageSquarePlusIcon aria-hidden className="size-3.5" />
        <span className="max-sm:hidden">{gt({
          context: "button, new chat thread",
        })`Start thread`}</span>
      </MenuTrigger>
      <MenuPopup align="end" className="max-h-80">
        <MenuGroup>
          <MenuGroupLabel>{gt`Start in project`}</MenuGroupLabel>
          {projects.map((project) => (
            <MenuItem key={project.id} onClick={() => void start(project.id)}>
              <span className="min-w-0 truncate">{project.title}</span>
            </MenuItem>
          ))}
        </MenuGroup>
      </MenuPopup>
    </Menu>
  );
}
