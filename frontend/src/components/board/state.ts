// What the board keeps between visits, in the local storage of this T3 Code window.
import { EnvironmentId, ProjectId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { IssueRef } from "@t3tools/contracts/issue";
import { ModelSelection } from "@t3tools/contracts/modelSelection";
import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";
import { create } from "zustand";

import {
  readLocalStorageValue,
  useLocalStorage,
  writeLocalStorageValue,
} from "~/hooks/useLocalStorage";

import { ANSWER_RULES, DEFAULT_PROMPT, NO_FILTER, QA_RULES, type Ticket } from "./logic";

/** What the Jira dialog and the board share. It ends with the window. */
export const useBoardStore = create<{
  /** The Jira dialog is open. */
  readonly jira: boolean;
  readonly picked: ReadonlyMap<string, Ticket>;
  /** The ticket that shows in the Jira dialog. */
  readonly ticket: Ticket | null;
  /** The tickets of the open start dialog. Empty for a written task. */
  readonly start: ReadonlyArray<Ticket> | null;
}>(() => ({ jira: false, picked: new Map(), ticket: null, start: null }));

const Settings = Schema.Struct({
  prompt: Schema.String,
  /** The agent of the last start. Null: the default of the project. */
  model: Schema.NullOr(ModelSelection),
  worktree: Schema.Boolean,
  /** How many agents work at the same time. The other starts wait. */
  agents: Schema.Number,
  autopilot: Schema.Boolean,
  answerForMe: Schema.Boolean,
  answerRules: Schema.String,
  qaRules: Schema.String,
  qaRounds: Schema.Number,
  mergeRequest: Schema.Boolean,
  /** The settings of an earlier version do not have it. Without a default, all settings would be lost. */
  fixPipeline: Schema.Boolean.pipe(Schema.withDecodingDefault(Effect.succeed(true))),
  /** The status that a ticket gets, by tracker project. Empty: do not move it. */
  startStatus: Schema.Record(Schema.String, Schema.String),
  doneStatus: Schema.Record(Schema.String, Schema.String),
});
export type BoardSettings = typeof Settings.Type;
const FIRST_SETTINGS: BoardSettings = {
  prompt: DEFAULT_PROMPT,
  model: null,
  worktree: true,
  agents: 4,
  autopilot: false,
  answerForMe: false,
  answerRules: ANSWER_RULES,
  qaRules: QA_RULES,
  qaRounds: 2,
  mergeRequest: true,
  fixPipeline: true,
  startStatus: {},
  doneStatus: {},
};

const View = Schema.Struct({
  /** Width of the panel at the right, in pixels. */
  side: Schema.Number,
  project: Schema.String,
});
const FIRST_VIEW: typeof View.Type = { side: 620, project: "" };

const Names = Schema.Array(Schema.String);
const Filter = Schema.Struct({
  state: Schema.Literals(["open", "closed", "all"]),
  who: Schema.Literals(["all", "assigned", "authored", "mentioned"]),
  sort: Schema.Literals(["updated", "created"]),
  updated: Schema.Number,
  created: Schema.Number,
  sprint: Schema.Boolean,
  fields: Schema.Record(Schema.String, Schema.Struct({ only: Names, hide: Names })),
});

/** The values of the filters that only Jira has, for the Jira projects of `projects`. */
const Values = Schema.Struct({
  projects: Schema.String,
  at: Schema.Number,
  status: Names,
  type: Names,
  priority: Names,
  component: Names,
});

/** A thread that the board must start. It is a card in Working until the thread exists. */
const Start = Schema.Struct({
  threadId: ThreadId,
  environmentId: EnvironmentId,
  projectId: ProjectId,
  ticket: Schema.NullOr(
    Schema.Struct({
      ref: IssueRef,
      host: Schema.String,
      key: Schema.String,
      title: Schema.String,
      url: Schema.String,
    }),
  ),
  title: Schema.String,
  /** The prompt with its placeholders, or the text of a written task. */
  prompt: Schema.String,
  model: ModelSelection,
  worktree: Schema.Boolean,
  base: Schema.String,
  fromOrigin: Schema.Boolean,
  /** The status that the ticket gets. Empty: do not move it. */
  moveTo: Schema.String,
  autopilot: Schema.Boolean,
  /** `started`: the agent works, but the board does not have the thread yet. */
  state: Schema.Literals(["waits", "starts", "started", "failed"]),
  error: Schema.String,
});
export type Start = typeof Start.Type;

/** An Autopilot run that the board must start when the thread has its worktree. */
const Pending = Schema.Struct({
  id: Schema.String,
  threadId: ThreadId,
  environmentId: EnvironmentId,
  worktree: Schema.Boolean,
  /** The text of a written task. Empty: the run reads the ticket. */
  task: Schema.String,
  error: Schema.String,
});
export type Pending = typeof Pending.Type;

const stored = <T, E>(name: string, schema: Schema.Codec<T, E>, first: T) => ({
  // The React compiler sees a hook only by this kind of name.
  useValue: () => useLocalStorage(`prompt-factory:${name}`, first, schema),
  read: () => readLocalStorageValue(`prompt-factory:${name}`, first, schema),
  write: (value: T | ((now: T) => T)) =>
    writeLocalStorageValue(`prompt-factory:${name}`, value, first, schema),
});

export const settingsStore = stored("settings", Settings, FIRST_SETTINGS);
export const viewStore = stored("view", View, FIRST_VIEW);
/** The board opened by itself once. */
export const openedStore = stored("opened", Schema.Boolean, false);
export const filterStore = stored("filters", Filter, NO_FILTER);
export const valuesStore = stored("values", Values, {
  projects: "",
  at: 0,
  status: [],
  type: [],
  priority: [],
  component: [],
});
export const startsStore = stored("starts", Schema.Array(Start), []);
export const pendingStore = stored("autopilot", Schema.Array(Pending), []);

export const changeStart = (threadId: string, change: Partial<Start> | null) =>
  startsStore.write((all) =>
    change === null
      ? all.filter((each) => each.threadId !== threadId)
      : all.map((each) => (each.threadId === threadId ? { ...each, ...change } : each)),
  );
export const changePending = (id: string, change: Partial<Pending> | null) =>
  pendingStore.write((all) =>
    change === null
      ? all.filter((each) => each.id !== id)
      : all.map((each) => (each.id === id ? { ...each, ...change } : each)),
  );
