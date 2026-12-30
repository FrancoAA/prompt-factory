// Reads the threads of T3 Code as cards.
import { useAtomValue } from "@effect/atom-react";
import { request } from "@t3tools/client-runtime/rpc";
import type { EnvironmentThreadShell } from "@t3tools/client-runtime/state/models";
import {
  createEnvironmentQueryAtomFamily,
  squashAtomCommandFailure,
  type AtomCommandResult,
} from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { ORCHESTRATION_V2_WS_METHODS } from "@t3tools/contracts/orchestrationV2";
import * as Effect from "effect/Effect";
import * as Option from "effect/Option";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import { useEffect, useState } from "react";

import { connectionAtomRuntime } from "~/connection/runtime";
import { useVisibleThreadShells } from "~/state/entities";
import { serverEnvironment } from "~/state/server";

import { useWorkflowEnvironmentIds } from "../workflows/useWorkflowEnvironmentIds";
import { firstSentence, laneOf, ticketId, type Auto, type Lane } from "./logic";
import { startsStore } from "./state";

export const WORKFLOW = "prompt-factory";

export const words = (error: unknown) =>
  error instanceof Error && error.message ? error.message : String(error);

/** Fails with the error of the command, so that one `try` handles all calls. */
export async function done<A, E>(result: Promise<AtomCommandResult<A, E>>): Promise<A> {
  const value = await result;
  if (value._tag === "Failure") throw squashAtomCommandFailure(value);
  return value.value;
}

/** The path of a webhook that `scripts/install.sh` found: `hook` is Autopilot, `jira` is the search of
 * Jira. Undefined: not read yet. Null: not installed. */
export function useWebhook(name: "hook" | "jira") {
  const [path, setPath] = useState<string | null>();
  useEffect(() => {
    let current = true;
    fetch("/prompt-factory.json", { cache: "no-store" })
      .then((answer) => (answer.ok ? answer.json() : null))
      .then((file) =>
        typeof file?.[name] === "string" && file[name].startsWith("/api/hooks/")
          ? file[name]
          : null,
      )
      .catch(() => null)
      .then((found: string | null) => current && setPath(found));
    return () => {
      current = false;
    };
  }, [name]);
  return path;
}

export interface Card {
  readonly thread: EnvironmentThreadShell;
  readonly auto: Auto | undefined;
  readonly lane: Lane;
}

/** The newest Autopilot run of each thread, by environment and thread id. */
function useAutos(): ReadonlyMap<string, Auto> {
  const live = useAtomValue(
    serverEnvironment.workflowsLiveAcross(JSON.stringify(useWorkflowEnvironmentIds())),
  );
  const autos = new Map<string, Auto>();
  for (const { environmentId, result } of live) {
    const snapshot = Option.getOrUndefined(AsyncResult.value(result));
    for (const run of snapshot?.runs ?? []) {
      if (run.workflow !== WORKFLOW || run.subject?.kind !== "thread") continue;
      const id = `${environmentId}:${run.subject.key}`;
      // The list starts with the newest run.
      if (autos.has(id)) continue;
      autos.set(id, { run, question: snapshot?.questions.find((q) => q.runId === run.runId) });
    }
  }
  return autos;
}

/** All cards of the board. The threads of helpers, such as QA, are a part of their card. */
export function useCards(): ReadonlyArray<Card> {
  const autos = useAutos();
  return useVisibleThreadShells()
    .filter((thread) => thread.archivedAt === null && !thread.workflowRun)
    .map((thread) => {
      const auto = autos.get(`${thread.environmentId}:${thread.id}`);
      return { thread, auto, lane: laneOf(thread, auto) };
    });
}

/**
 * The first sentence of the agent's last message. The thread list of T3 Code does not have it, so this
 * reads the end of the thread: once for each run, because `run` is a part of the key.
 */
export const lastSentence = createEnvironmentQueryAtomFamily(connectionAtomRuntime, {
  label: "prompt-factory:last-sentence",
  staleTimeMs: Number.POSITIVE_INFINITY,
  execute: ({ threadId }: { readonly threadId: ThreadId; readonly run: string }) =>
    Effect.map(
      request(ORCHESTRATION_V2_WS_METHODS.getThreadProjection, {
        threadId,
        acceptPrunedOffWindowMessages: true,
      }),
      ({ messages }) =>
        firstSentence(messages.findLast((each) => each.role === "assistant")?.text ?? ""),
    ),
});

export const threadKey = (thread: { readonly environmentId: EnvironmentId; readonly id: string }) =>
  `${thread.environmentId}:${thread.id}`;

/** The starts that have no thread yet. */
export function useWaitingStarts(cards: ReadonlyArray<Card>) {
  const [starts] = startsStore.useValue();
  const threads = new Set(cards.map(({ thread }) => thread.id));
  return starts.filter((start) => !threads.has(start.threadId));
}

/** The tickets that have a card, without the cards in Done. */
export function useTicketsOnBoard(): ReadonlySet<string> {
  const cards = useCards();
  return new Set([
    ...cards.flatMap(({ thread, lane }) =>
      lane === "done"
        ? []
        : (thread.issues ?? []).map((link) =>
            ticketId({ environmentId: thread.environmentId, ...link }),
          ),
    ),
    ...useWaitingStarts(cards).flatMap(({ environmentId, ticket }) =>
      ticket === null ? [] : [ticketId({ environmentId, ...ticket.ref, host: ticket.host })],
    ),
  ]);
}
