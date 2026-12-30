// What T3 Code does not read from Jira: the type, the priority, the component and the sprint. The
// workflow `prompt-factory-jira` asks Jira, and the board reads the answer from the run.
import { createEnvironmentRpcCommand } from "@t3tools/client-runtime/state/runtime";
import type { IssueSummary } from "@t3tools/contracts/issue";
import { WS_METHODS } from "@t3tools/contracts/rpc";
import { useEffect, useEffectEvent, useRef, useState } from "react";

import { connectionAtomRuntime } from "~/connection/runtime";
import { useEnvironmentHttpBaseUrl, usePrimaryEnvironmentId } from "~/state/environments";
import { useDebouncedValue } from "~/state/queries";
import { useAtomCommand } from "~/state/use-atom-command";

import type { TicketFilter } from "./logic";
import { valuesStore } from "./state";
import { done, useWebhook, words } from "./useBoard";

const DAY = 86_400_000;
const readRun = createEnvironmentRpcCommand(connectionAtomRuntime, {
  label: "prompt-factory:jira",
  tag: WS_METHODS.workflowsGet,
});

/** Asks the workflow. Null: the user gave no Jira token. */
function useAsk() {
  const path = useWebhook("jira");
  const environmentId = usePrimaryEnvironmentId();
  const server = useEnvironmentHttpBaseUrl(environmentId);
  const read = useAtomCommand(readRun, { reportFailure: false });
  if (typeof path !== "string" || environmentId === null || server === null) return null;
  return async <T>(question: object): Promise<T> => {
    const answer = await fetch(new URL(path, server), {
      method: "POST",
      body: JSON.stringify({ ...question, id: crypto.randomUUID() }),
    });
    if (answer.status === 429) throw new Error("Too many searches in one minute. Wait a moment.");
    if (!answer.ok) throw new Error(`T3 Code did not start the search (${answer.status}).`);
    const { runId } = (await answer.json()) as { runId: string };
    for (const end = Date.now() + 30_000; Date.now() < end; ) {
      const { run, steps } = await done(read({ environmentId, input: { runId } }));
      if (run.status === "skipped") {
        // T3 Code cuts a long result of a step, so the workflow gives its answer in parts.
        const part = (index: number) => steps.find((step) => step.name === `part ${index}`)?.result;
        let text = "";
        for (let index = 0; typeof part(index) === "string"; index++) text += part(index);
        const result = JSON.parse(text) as T & { readonly error?: string };
        if (result.error) throw new Error(result.error);
        return result;
      }
      if (run.endedAt !== null || run.status === "paused") break;
      await new Promise((resolve) => setTimeout(resolve, 150));
    }
    throw new Error("Jira did not answer.");
  };
}

export interface JiraSearch extends TicketFilter {
  readonly words: string;
  /** The keys of the Jira projects. */
  readonly projects: ReadonlyArray<string>;
}

/** All filters in one search of Jira. Null: no search. The old tickets stay until the new ones come. */
export function useJiraSearch(query: JiraSearch | null) {
  const ask = useAsk();
  const search = useDebouncedValue(query === null ? "" : JSON.stringify(query), 300);
  const [found, setFound] = useState<{
    readonly tickets: ReadonlyArray<IssueSummary>;
    readonly next: string;
    readonly error: string | null;
    readonly state: "ready" | "loads" | "loads more";
  }>({ tickets: [], next: "", error: null, state: "ready" });
  const last = useRef(0);
  const read = async (next: string) => {
    if (ask === null || search === "") return;
    const id = ++last.current;
    setFound((now) => ({ ...now, state: next ? "loads more" : "loads" }));
    try {
      const page = await ask<{ tickets: ReadonlyArray<IssueSummary>; next: string }>({
        ...JSON.parse(search),
        read: "search",
        next,
      });
      if (id !== last.current) return;
      setFound((now) => ({
        tickets: next ? [...now.tickets, ...page.tickets] : page.tickets,
        next: page.next,
        error: null,
        state: "ready",
      }));
    } catch (error) {
      if (id !== last.current) return;
      setFound((now) => ({
        ...now,
        ...(next ? {} : { tickets: [], next: "" }),
        error: words(error),
        state: "ready",
      }));
    }
  };
  const start = useEffectEvent(() => void read(""));
  const ready = ask !== null;
  useEffect(() => start(), [search, ready]);
  return {
    ...found,
    // The search waits a moment after the last click.
    loads: found.state === "loads" || (query !== null && JSON.stringify(query) !== search),
    refresh: () => void read(""),
    more: () => read(found.next),
  };
}

/** The values of the menus that only Jira knows. The board reads them again after a day. */
export function useJiraValues(projects: ReadonlyArray<string>) {
  const ask = useAsk();
  const [values] = valuesStore.useValue();
  const [error, setError] = useState("");
  const key = projects.join(" ");
  const read = useEffectEvent(async () => {
    const now = valuesStore.read();
    if (ask === null || key === "" || (now.projects === key && Date.now() - now.at < DAY)) return;
    try {
      const answer = await ask<Omit<typeof now, "projects" | "at">>({ read: "values", projects });
      valuesStore.write({ ...answer, projects: key, at: Date.now() });
      setError("");
    } catch (problem) {
      setError(words(problem));
    }
  });
  const ready = ask !== null;
  useEffect(() => void read(), [key, ready]);
  return { values: ready && values.projects === key ? values : null, error };
}
