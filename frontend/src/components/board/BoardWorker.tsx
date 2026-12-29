// Starts the waiting threads and their Autopilot runs. It has no screen. The layout of
// T3 Code holds it, so it works on all pages. With two windows, only one of them does the work.
import {
  executeAtomQuery,
  squashAtomCommandFailure,
  type AtomCommandResult,
} from "@t3tools/client-runtime/state/runtime";
import { scheduledTaskWorktreeBaseRef } from "@t3tools/client-runtime/scheduled-task-worktree";
import { resolveProjectSettings } from "@t3tools/shared/projectSettings";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { IssueRef, ThreadIssueLink } from "@t3tools/contracts/issue";
import { useNavigate } from "@tanstack/react-router";
import { useEffect, useEffectEvent, useState } from "react";

import { toastManager } from "~/components/ui/toast";
import { newMessageId } from "~/lib/utils";
import { appAtomRegistry } from "~/rpc/atomRegistry";
import { readProjects } from "~/state/entities";
import {
  readEnvironment,
  useEnvironmentHttpBaseUrl,
  usePrimaryEnvironmentId,
} from "~/state/environments";
import { issueEnvironment, refreshIssueLists } from "~/state/issues";
import { threadEnvironment } from "~/state/threads";
import { vcsEnvironment } from "~/state/vcs";
import { useOrchestrationCommand } from "~/state/use-orchestration-command";
import { useAtomCommand } from "~/state/use-atom-command";

import { branchName, firstMessage, freeName, ticketValues } from "./logic";
import {
  changePending,
  changeStart,
  openedStore,
  pendingStore,
  settingsStore,
  startsStore,
  type Pending,
  type Start,
} from "./state";
import { useCards, threadKey } from "./useBoard";

export const words = (error: unknown) =>
  error instanceof Error && error.message ? error.message : String(error);

/** Fails with the error of the command, so that one `try` handles all calls. */
export async function done<A, E>(result: Promise<AtomCommandResult<A, E>>): Promise<A> {
  const value = await result;
  if (value._tag === "Failure") throw squashAtomCommandFailure(value);
  return value.value;
}

const readTicket = (environmentId: EnvironmentId, input: IssueRef) =>
  done(executeAtomQuery(appAtomRegistry, issueEnvironment.detail({ environmentId, input })));

const refOf = ({ projectId, tracker, host, scope, key }: ThreadIssueLink): IssueRef => ({
  projectId,
  tracker,
  host,
  scope,
  key,
});

/** One window works. It keeps the lock until it closes. */
function useOnlyWorker() {
  const [works, setWorks] = useState(false);
  useEffect(() => {
    if (navigator.locks === undefined) {
      setWorks(true);
      return;
    }
    let release = () => {};
    const stop = new AbortController();
    navigator.locks
      .request("prompt-factory", { signal: stop.signal }, () => {
        setWorks(true);
        return new Promise<void>((resolve) => (release = resolve));
      })
      .catch(() => {});
    return () => {
      stop.abort();
      release();
    };
  }, []);
  return works;
}

/** The path of the workflow's webhook. Undefined: not read yet. Null: Autopilot is not installed. */
export function useAutopilotPath() {
  const [path, setPath] = useState<string | null>();
  useEffect(() => {
    let current = true;
    fetch("/prompt-factory.json", { cache: "no-store" })
      .then((answer) => (answer.ok ? answer.json() : null))
      .then((file) =>
        typeof file?.hook === "string" && file.hook.startsWith("/api/hooks/") ? file.hook : null,
      )
      .catch(() => null)
      .then((found: string | null) => current && setPath(found));
    return () => {
      current = false;
    };
  }, []);
  return path;
}

/** T3 Code looks the same with the board in it. So the first time, the board opens by itself. */
function useFirstVisit() {
  const navigate = useNavigate();
  useEffect(() => {
    if (openedStore.read()) return;
    openedStore.write(true);
    void navigate({ to: "/board", search: {} });
  }, [navigate]);
}

export function BoardWorker() {
  useFirstVisit();
  const works = useOnlyWorker();
  const cards = useCards();
  const [starts] = startsStore.useValue();
  const [pending] = pendingStore.useValue();
  const [settings] = settingsStore.useValue();
  const path = useAutopilotPath();
  const primary = usePrimaryEnvironmentId();
  const server = useEnvironmentHttpBaseUrl(primary);
  const startTurn = useOrchestrationCommand(threadEnvironment.startTurn, { reportFailure: false });
  const readRefs = useAtomCommand(vcsEnvironment.readRefs, { reportFailure: false });
  const linkIssue = useAtomCommand(threadEnvironment.linkIssue, { reportFailure: false });
  const setState = useAtomCommand(issueEnvironment.setState, { reportFailure: false });

  const launch = async (start: Start) => {
    changeStart(start.threadId, { state: "starts", error: "" });
    try {
      const project = readProjects().find(
        (each) => each.id === start.projectId && each.environmentId === start.environmentId,
      );
      if (project === undefined) throw new Error("The project is not in T3 Code any more.");
      const ticket =
        start.ticket === null ? null : await readTicket(start.environmentId, start.ticket.ref);
      const config = readEnvironment(start.environmentId)?.serverConfig;
      if (config === null || config === undefined) throw new Error("T3 Code is not connected.");
      const runtimeMode = resolveProjectSettings(config.settings, project.id, project).settings
        .defaultRuntimeMode;
      const branches = async (query?: string) => {
        const list = await done(
          readRefs({
            environmentId: start.environmentId,
            input: {
              cwd: project.workspaceRoot,
              limit: 100,
              ...(query === undefined ? {} : { query }),
            },
          }),
        );
        if (!list.isRepo)
          throw new Error(
            "The project folder is not a git repository. Work in the project folder instead.",
          );
        return list.refs;
      };
      let baseBranch = "";
      let branch = "";
      if (start.worktree) {
        // With no choice of the user, a worktree starts from the default branch.
        baseBranch = start.base || scheduledTaskWorktreeBaseRef("", await branches());
        branch = branchName(
          config.settings.branchNamePrefix,
          start.ticket?.key ?? "",
          start.ticket?.title ?? start.title,
        );
        // An earlier thread of the same ticket has its own branch.
        const taken = await branches(branch);
        branch = freeName(
          branch,
          taken.map((each) => each.name),
        );
      }
      const createdAt = new Date().toISOString();
      await done(
        startTurn({
          environmentId: start.environmentId,
          input: {
            threadId: start.threadId,
            message: {
              messageId: newMessageId(),
              role: "user",
              attachments: [],
              text: firstMessage({
                prompt: start.prompt,
                ticket,
                worktree: start.worktree,
                autopilot: start.autopilot,
              }),
            },
            modelSelection: start.model,
            runtimeMode,
            interactionMode: "default",
            createdAt,
            bootstrap: {
              createThread: {
                projectId: project.id,
                title: start.title,
                modelSelection: start.model,
                runtimeMode,
                interactionMode: "default",
                branch: null,
                worktreePath: null,
                createdAt,
              },
              ...(start.worktree
                ? {
                    prepareWorktree: {
                      projectCwd: project.workspaceRoot,
                      requireWorktree: true,
                      baseBranch,
                      ...(start.fromOrigin ? { startFromOrigin: true } : {}),
                      branch,
                    },
                    runSetupScript: true,
                  }
                : {}),
            },
          },
        }),
      );
      if (start.autopilot)
        pendingStore.write((all) => [
          ...all,
          {
            id: crypto.randomUUID(),
            threadId: start.threadId,
            environmentId: start.environmentId,
            worktree: start.worktree,
            task: start.ticket === null ? start.prompt : "",
            error: "",
          },
        ]);
      changeStart(start.threadId, { state: "started" });
      if (start.ticket !== null) await afterStart(start, start.ticket);
    } catch (error) {
      changeStart(start.threadId, { state: "failed", error: words(error) });
    }
  };

  /** The thread works already, so a problem here is only a message. */
  const afterStart = async (start: Start, ticket: NonNullable<Start["ticket"]>) => {
    const { environmentId, threadId } = start;
    const { ref } = ticket;
    try {
      await done(
        linkIssue({
          environmentId,
          input: {
            threadId,
            ...ref,
            host: ticket.host,
            url: ticket.url,
            displayKey: ticket.key,
            title: ticket.title,
            source: "manual",
          },
        }),
      );
      if (start.moveTo) {
        await done(setState({ environmentId, input: { ...ref, state: start.moveTo } }));
        refreshIssueLists(environmentId);
      }
    } catch (error) {
      toastManager.add({
        type: "error",
        title: `${ticket.key}: the ticket did not change`,
        description: words(error),
      });
    }
  };

  const startAutopilot = async (item: Pending) => {
    const card = cards.find(
      ({ thread }) => threadKey(thread) === `${item.environmentId}:${item.threadId}`,
    );
    if (card === undefined) return;
    const { thread } = card;
    try {
      if (path === null || path === undefined || server === null)
        throw new Error("Autopilot is not installed. Run scripts/install.sh again.");
      const link = thread.issues?.[0];
      const { ticket } =
        link === undefined
          ? { ticket: "" }
          : ticketValues(await readTicket(thread.environmentId, refOf(link)));
      const answer = await fetch(new URL(path, server), {
        method: "POST",
        body: JSON.stringify({
          id: item.id,
          threadId: thread.id,
          project: thread.projectId,
          worktreePath: thread.worktreePath,
          runtimeMode: thread.runtimeMode,
          model: thread.modelSelection,
          name: thread.title,
          key: link?.displayKey ?? "",
          url: link?.url ?? "",
          task: ticket || `The task:\n${item.task || thread.title}`,
          answerForMe: settings.answerForMe,
          answerRules: settings.answerRules,
          qaRules: settings.qaRules,
          qaRounds: settings.qaRounds,
          mergeRequest: settings.mergeRequest,
        }),
      });
      if (!answer.ok) throw new Error(`T3 Code did not start the workflow (${answer.status}).`);
      changePending(item.id, null);
    } catch (error) {
      changePending(item.id, { error: words(error) });
    }
  };

  // A start that a closed window left in the middle: the thread exists, or the user tries again.
  const cleanUp = useEffectEvent(() => {
    for (const start of startsStore
      .read()
      .filter((each) => each.state === "starts" || each.state === "started")) {
      const exists = cards.some(({ thread }) => thread.id === start.threadId);
      changeStart(
        start.threadId,
        exists ? null : { state: "failed", error: "T3 Code closed before the thread started." },
      );
    }
  });
  const [busy] = useState(() => new Set<string>());
  const next = useEffectEvent(() => {
    // A start stays in the list until its thread has a run, so that its card and its place do not get lost.
    const running = new Set(
      cards.filter(({ thread }) => thread.latestRun !== null).map(({ thread }) => thread.id),
    );
    const working = new Set([
      ...cards.filter((card) => card.lane === "working").map(({ thread }) => thread.id),
      ...starts
        .filter(
          (each) =>
            each.state === "starts" || (each.state === "started" && !running.has(each.threadId)),
        )
        .map((each) => each.threadId),
    ]).size;
    for (const start of starts)
      if (start.state === "started" && running.has(start.threadId))
        changeStart(start.threadId, null);
    for (const start of starts
      .filter((each) => each.state === "waits")
      .slice(0, Math.max(0, settings.agents - working)))
      if (!busy.has(start.threadId)) {
        busy.add(start.threadId);
        void launch(start).finally(() => busy.delete(start.threadId));
      }
    for (const item of pending) {
      if (item.error || busy.has(item.id) || path === undefined) continue;
      const card = cards.find(({ thread }) => thread.id === item.threadId);
      // T3 Code makes the worktree after the thread. The helpers need its path.
      if (card === undefined || (item.worktree && card.thread.worktreePath === null)) continue;
      busy.add(item.id);
      void startAutopilot(item).finally(() => busy.delete(item.id));
    }
  });
  useEffect(() => {
    if (works) cleanUp();
  }, [works]);
  useEffect(() => {
    if (works) next();
  });
  return null;
}
