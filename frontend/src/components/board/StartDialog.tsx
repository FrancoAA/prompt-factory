// Starts threads: one for each ticket, or one for a written task.
import { useAtomValue } from "@effect/atom-react";
import { scheduledTaskDefaultModel } from "@t3tools/client-runtime/scheduled-task-model";
import { scheduledTaskWorktreeBaseRef } from "@t3tools/client-runtime/scheduled-task-worktree";
import type { EnvironmentProject } from "@t3tools/client-runtime/state/models";
import { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import type { IssueRef } from "@t3tools/contracts/issue";
import { createModelSelection } from "@t3tools/shared/model";
import { resolveProjectSettings } from "@t3tools/shared/projectSettings";
import { ChevronDownIcon, PlayIcon, XIcon } from "lucide-react";
import { useState, type ReactNode } from "react";

import { Button } from "~/components/ui/button";
import { Checkbox } from "~/components/ui/checkbox";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "~/components/ui/dialog";
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from "~/components/ui/select";
import { Textarea } from "~/components/ui/textarea";
import { useEnvironmentSettings } from "~/hooks/useSettings";
import { getCustomModelOptionsByInstance } from "~/modelSelection";
import { newThreadId } from "~/lib/utils";
import { providerInstanceEntriesFor } from "~/providerInstances";
import { useProjects } from "~/state/entities";
import { useEnvironments, usePrimaryEnvironmentId } from "~/state/environments";
import { issueEnvironment } from "~/state/issues";
import { usePaginatedBranches } from "~/state/queries";
import { useEnvironmentQuery } from "~/state/query";
import { providersIgnoringCheckedAtAtom } from "~/state/server";

import { ProviderModelPicker } from "../chat/ProviderModelPicker";
import { SETTINGS_PICKER_TRIGGER_CLASSNAME } from "../settings/settingsLayout";
import { WorktreeBaseBranchPicker } from "../WorktreeBaseBranchPicker";
import { ticketId, type Ticket } from "./logic";
import { settingsStore, startsStore, type Start } from "./state";

export const refOf = (ticket: Ticket): IssueRef => ({
  projectId: ticket.projectId,
  tracker: ticket.tracker,
  host: ticket.host,
  scope: ticket.scope,
  key: ticket.key,
});
const projectKey = (project: Pick<EnvironmentProject, "environmentId" | "id">) =>
  `${project.environmentId}:${project.id}`;
const scopeKey = (ticket: Pick<Ticket, "host" | "scope">) => `${ticket.host} ${ticket.scope}`;

export function Field(props: {
  readonly label: ReactNode;
  readonly children: ReactNode;
  readonly hint?: ReactNode;
}) {
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <span className="text-xs font-medium text-muted-foreground">{props.label}</span>
      {props.children}
      {props.hint ? <span className="text-xs text-muted-foreground">{props.hint}</span> : null}
    </div>
  );
}

export function Check(props: {
  readonly checked: boolean;
  readonly onChecked: (on: boolean) => void;
  readonly label: string;
  readonly hint?: string;
  readonly disabled?: boolean;
}) {
  return (
    <label className="flex items-start gap-2 text-sm">
      <Checkbox
        checked={props.checked}
        disabled={props.disabled}
        onCheckedChange={(on) => props.onChecked(on === true)}
        className="mt-0.5"
      />
      <span className="flex flex-col">
        {props.label}
        {props.hint ? <span className="text-xs text-muted-foreground">{props.hint}</span> : null}
      </span>
    </label>
  );
}

function ProjectSelect(props: {
  readonly projects: ReadonlyArray<EnvironmentProject>;
  readonly value: string;
  readonly onValue: (key: string) => void;
  readonly label: string;
}) {
  const now = props.projects.find((project) => projectKey(project) === props.value);
  return (
    <Select value={props.value} onValueChange={(value) => props.onValue(String(value))}>
      <SelectTrigger size="sm" className="w-44 min-w-0 shrink-0" aria-label={props.label}>
        <SelectValue>{now?.title ?? "Choose a project"}</SelectValue>
      </SelectTrigger>
      <SelectPopup>
        {props.projects.map((project) => (
          <SelectItem key={projectKey(project)} value={projectKey(project)}>
            {project.title}
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}

/** The statuses that a ticket can go to, read from one ticket of its tracker project. */
export function StatusSelect(props: {
  readonly ticket: Pick<Ticket, "environmentId">;
  readonly reference: IssueRef;
  readonly value: string;
  readonly onValue: (status: string) => void;
}) {
  const query = useEnvironmentQuery(
    issueEnvironment.detail({ environmentId: props.ticket.environmentId, input: props.reference }),
  );
  const states = query.data?.states ?? [];
  if (query.data === null)
    return (
      <span className="text-xs text-muted-foreground">{query.error ?? "Reads the statuses…"}</span>
    );
  if (states.length === 0)
    return <span className="text-xs text-muted-foreground">You cannot move this ticket.</span>;
  const value = states.some((state) => state.name === props.value) ? props.value : "";
  return (
    <Select value={value} onValueChange={(next) => props.onValue(String(next))}>
      <SelectTrigger size="sm" className="w-48 min-w-0" aria-label="Move the ticket to">
        <SelectValue>{value || "Do not move"}</SelectValue>
      </SelectTrigger>
      <SelectPopup>
        <SelectItem value="">Do not move</SelectItem>
        {states.map((state) => (
          <SelectItem key={state.name} value={state.name}>
            {state.name}
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}

export function StartDialog(props: {
  /** Empty for a written task. */
  readonly tickets: ReadonlyArray<Ticket>;
  readonly free: number;
  readonly autopilotReady: boolean;
  readonly onClose: () => void;
  readonly onStarted: (tickets: ReadonlyArray<Ticket>) => void;
}) {
  const isTask = props.tickets.length === 0;
  const [settings, setSettings] = settingsStore.useValue();
  const [tickets, setTickets] = useState(props.tickets);
  const [task, setTask] = useState("");
  const [prompt, setPrompt] = useState(settings.prompt);
  const [autopilot, setAutopilot] = useState(settings.autopilot && props.autopilotReady);
  const [worktree, setWorktree] = useState(settings.worktree);
  const [base, setBase] = useState("");
  const [fromOrigin, setFromOrigin] = useState<boolean | null>(null);
  const [model, setModel] = useState<ModelSelection | null>(settings.model);
  const [startStatus, setStartStatus] = useState(settings.startStatus);
  const [chosen, setChosen] = useState<Readonly<Record<string, string>>>({});

  const { environments } = useEnvironments();
  const primary = usePrimaryEnvironmentId();
  const allProjects = useProjects().filter((project) => project.archivedAt == null);
  // A ticket runs where its tracker is. The tracker says the project, so this is right already.
  const projectOf = (ticket: Ticket) =>
    chosen[ticketId(ticket)] ??
    projectKey({ environmentId: ticket.environmentId, id: ticket.projectId });
  const taskProject = chosen.task ?? (allProjects[0] ? projectKey(allProjects[0]) : "");
  const used = [...new Set(isTask ? [taskProject] : tickets.map(projectOf))];
  const one =
    used.length === 1 ? allProjects.find((project) => projectKey(project) === used[0]) : undefined;
  const first = allProjects.find((project) => projectKey(project) === used[0]);
  const environment = environments.find(
    (each) => each.environmentId === (first?.environmentId ?? primary),
  );
  const config = environment?.serverConfig ?? null;
  // With no server there is no project, so the dialog has nothing to start.
  const environmentId = environment?.environmentId ?? EnvironmentId.make("none");
  const providers = useAtomValue(providersIgnoringCheckedAtAtom(environmentId));
  const full = useEnvironmentSettings(environmentId);

  const entries =
    config === null
      ? []
      : providerInstanceEntriesFor(providers, config.settings, first?.id ?? null);
  const selection =
    model !== null &&
    entries.some((entry) => entry.instanceId === model.instanceId && entry.enabled)
      ? model
      : config === null
        ? null
        : scheduledTaskDefaultModel({ settings: config.settings, providers }, first ?? null);
  const projectSettings =
    config === null || first === undefined
      ? null
      : resolveProjectSettings(config.settings, first.id, first).settings;
  // Until the user picks one, the picker shows the default branch.
  const branches = usePaginatedBranches({
    environmentId,
    cwd: worktree && base === "" ? (one?.workspaceRoot ?? null) : null,
    query: "",
  });
  const origin = fromOrigin ?? projectSettings?.newWorktreesStartFromOrigin ?? false;

  const count = isTask ? 1 : tickets.length;
  const waits = Math.max(0, count - props.free);
  const scopes = new Map(tickets.map((ticket) => [scopeKey(ticket), ticket] as const));
  const ready =
    selection !== null &&
    used.every((key) => allProjects.some((project) => projectKey(project) === key)) &&
    (isTask ? task.trim() !== "" : prompt.trim() !== "");
  // Tickets that move to another machine need their own checks there. Keep it simple: one machine.
  const local = used.every((key) => key.startsWith(`${primary}:`));

  const start = () => {
    if (!ready || selection === null) return;
    const project = (key: string) => allProjects.find((each) => projectKey(each) === key)!;
    const common = {
      model: selection,
      worktree,
      base: one === undefined ? "" : base,
      fromOrigin: worktree && origin,
      autopilot: autopilot && local,
      state: "waits" as const,
      error: "",
    };
    const starts: ReadonlyArray<Start> = isTask
      ? [
          {
            ...common,
            threadId: newThreadId(),
            environmentId: project(taskProject).environmentId,
            projectId: project(taskProject).id,
            ticket: null,
            title: task.trim().split("\n")[0]!.slice(0, 80),
            prompt: task.trim(),
            moveTo: "",
          },
        ]
      : tickets.map((ticket) => ({
          ...common,
          threadId: newThreadId(),
          environmentId: project(projectOf(ticket)).environmentId,
          projectId: project(projectOf(ticket)).id,
          ticket: {
            ref: refOf(ticket),
            host: ticket.host,
            key: ticket.displayKey,
            title: ticket.title,
            url: ticket.url,
          },
          title: `${ticket.displayKey} ${ticket.title}`,
          prompt,
          moveTo: startStatus[scopeKey(ticket)] ?? "",
        }));
    startsStore.write((all) => [...all, ...starts]);
    setSettings((now) => ({
      ...now,
      model: selection,
      worktree,
      startStatus,
      ...(props.autopilotReady ? { autopilot } : {}),
    }));
    props.onStarted(tickets);
    props.onClose();
  };

  return (
    <Dialog open onOpenChange={(open) => !open && props.onClose()}>
      <DialogPopup
        className="max-w-2xl"
        onKeyDown={(event) => {
          if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) start();
        }}
      >
        <DialogHeader>
          <DialogTitle>
            {isTask ? "New thread" : count > 1 ? `Start ${count} threads` : "Start a thread"}
          </DialogTitle>
          <DialogDescription>
            {isTask
              ? "For work that has no ticket."
              : count > 1
                ? "Each ticket gets its own thread and its own card."
                : "The ticket gets a thread and a card in Working."}
          </DialogDescription>
        </DialogHeader>
        <DialogPanel>
          {isTask ? (
            <>
              <Field label="What must the agent do?">
                <Textarea
                  autoFocus
                  value={task}
                  onChange={(event) => setTask(event.target.value)}
                  aria-label="Task"
                  className="min-h-28"
                />
              </Field>
              <Field label="Project">
                <ProjectSelect
                  projects={allProjects}
                  value={taskProject}
                  label="Project"
                  onValue={(key) => {
                    setChosen({ task: key });
                    setBase("");
                  }}
                />
              </Field>
            </>
          ) : (
            <ul className="max-h-56 divide-y overflow-y-auto rounded-lg border">
              {tickets.map((ticket) => (
                <li
                  key={ticketId(ticket)}
                  className="flex items-center gap-2 px-2.5 py-1.5 text-sm"
                >
                  <span className="shrink-0 text-xs font-medium text-muted-foreground">
                    {ticket.displayKey}
                  </span>
                  <span className="min-w-0 flex-1 truncate" title={ticket.title}>
                    {ticket.title}
                  </span>
                  <ProjectSelect
                    projects={allProjects.filter(
                      (project) => project.environmentId === ticket.environmentId,
                    )}
                    value={projectOf(ticket)}
                    label={`Project for ${ticket.displayKey}`}
                    onValue={(key) => {
                      setChosen({ ...chosen, [ticketId(ticket)]: key });
                      setBase("");
                    }}
                  />
                  {tickets.length > 1 ? (
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      aria-label={`Remove ${ticket.displayKey}`}
                      onClick={() => setTickets(tickets.filter((each) => each !== ticket))}
                    >
                      <XIcon />
                    </Button>
                  ) : null}
                </li>
              ))}
            </ul>
          )}

          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <Field label="Agent">
              {selection === null || environment === undefined ? (
                <span className="text-sm text-muted-foreground">No agent is ready in T3 Code.</span>
              ) : (
                <ProviderModelPicker
                  environmentId={environment.environmentId}
                  activeInstanceId={selection.instanceId}
                  model={selection.model}
                  lockedProvider={null}
                  instanceEntries={entries}
                  modelOptionsByInstance={getCustomModelOptionsByInstance(
                    full,
                    providers,
                    selection.instanceId,
                    selection.model,
                    { keepHiddenSelection: true },
                  )}
                  isComposerOwned={false}
                  // Without these it looks like plain text: it is made for the composer.
                  triggerClassName={`${SETTINGS_PICKER_TRIGGER_CLASSNAME} h-8 w-full px-[calc(--spacing(2.5)-1px)] text-left sm:h-7 sm:max-w-none`}
                  triggerSuffix={<ChevronDownIcon className="-me-1! size-3.5 opacity-70" />}
                  onInstanceModelChange={(instanceId, name) =>
                    setModel(createModelSelection(instanceId, name))
                  }
                />
              )}
            </Field>
            <Field label="Work in">
              <Select
                value={worktree ? "worktree" : "root"}
                onValueChange={(value) => setWorktree(value === "worktree")}
              >
                <SelectTrigger size="sm" aria-label="Work in">
                  <SelectValue>{worktree ? "A new worktree" : "The project folder"}</SelectValue>
                </SelectTrigger>
                <SelectPopup>
                  <SelectItem value="worktree">A new worktree</SelectItem>
                  <SelectItem value="root">The project folder</SelectItem>
                </SelectPopup>
              </Select>
            </Field>
            {worktree && one !== undefined ? (
              <Field label="Worktree from">
                <WorktreeBaseBranchPicker
                  key={projectKey(one)}
                  environmentId={one.environmentId}
                  cwd={one.workspaceRoot}
                  value={
                    base ||
                    (branches.data === null ? "" : scheduledTaskWorktreeBaseRef("", branches.refs))
                  }
                  onValueChange={setBase}
                  startFromOrigin={origin}
                  onStartFromOriginChange={setFromOrigin}
                />
              </Field>
            ) : null}
          </div>

          {isTask ? null : (
            <Field
              label={
                <span className="flex items-center gap-2">
                  Prompt
                  {prompt === settings.prompt ? null : (
                    <>
                      <span className="text-warning-foreground">Changed for this start</span>
                      <Button
                        size="xs"
                        variant="ghost"
                        className="ml-auto"
                        onClick={() => setPrompt(settings.prompt)}
                      >
                        Undo
                      </Button>
                      <Button
                        size="xs"
                        variant="ghost"
                        onClick={() => setSettings({ ...settings, prompt })}
                      >
                        Save as default
                      </Button>
                    </>
                  )}
                </span>
              }
              hint="Each thread gets the text of its own ticket in place of {{ticket}}."
            >
              <Textarea
                value={prompt}
                onChange={(event) => setPrompt(event.target.value)}
                aria-label="Prompt"
                spellCheck={false}
                className="max-h-48 min-h-28 overflow-y-auto [&_textarea]:font-mono [&_textarea]:text-xs"
              />
            </Field>
          )}

          <div className="flex flex-col gap-3">
            <Check
              checked={autopilot && local}
              onChecked={setAutopilot}
              disabled={!props.autopilotReady || !local}
              label="Autopilot"
              hint={
                !props.autopilotReady
                  ? "It is not installed. Run scripts/install.sh again."
                  : !local
                    ? "It works only for the projects on this computer."
                    : `QA checks the work, the agent fixes it${settings.mergeRequest ? `, then it opens the merge request${settings.fixPipeline ? " and fixes its pipeline" : ""}` : ""}.`
              }
            />
            {[...scopes.values()].map((ticket) => (
              <div key={scopeKey(ticket)} className="flex flex-wrap items-center gap-2 text-sm">
                {scopes.size > 1
                  ? `Move the ${ticket.scope} tickets to`
                  : tickets.length > 1
                    ? "Move the tickets to"
                    : "Move the ticket to"}
                <StatusSelect
                  ticket={ticket}
                  reference={refOf(ticket)}
                  value={startStatus[scopeKey(ticket)] ?? ""}
                  onValue={(status) =>
                    setStartStatus({ ...startStatus, [scopeKey(ticket)]: status })
                  }
                />
              </div>
            ))}
          </div>
        </DialogPanel>
        <DialogFooter>
          <span className="flex-1 self-center text-xs text-muted-foreground">
            {waits === 0
              ? ""
              : waits === count
                ? `${count > 1 ? "All wait" : "It waits"} for a free agent.`
                : `${waits} ${waits === 1 ? "waits" : "wait"} for a free agent.`}
          </span>
          <Button variant="outline" onClick={props.onClose}>
            Cancel
          </Button>
          <Button onClick={start} disabled={!ready} autoFocus={!isTask}>
            <PlayIcon />
            {count > 1 ? `Start ${count} threads` : "Start thread"}
          </Button>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}
