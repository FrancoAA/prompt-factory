// The board: the lanes, and the open thread at the right. The page has no sidebar.
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { ThreadIssueLink } from "@t3tools/contracts/issue";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { ArrowLeftIcon, MaximizeIcon, PencilIcon, PlusIcon, XIcon } from "lucide-react";
import { useEffect, useEffectEvent, useRef, useState } from "react";

import { Button } from "~/components/ui/button";
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from "~/components/ui/select";
import { SidebarInset } from "~/components/ui/sidebar";
import { toastManager } from "~/components/ui/toast";
import { isElectron } from "~/env";
import { useThreadActions } from "~/hooks/useThreadActions";
import { cn, newMessageId } from "~/lib/utils";
import { appAtomRegistry } from "~/rpc/atomRegistry";
import { useProjects } from "~/state/entities";
import { usePrimaryEnvironmentId } from "~/state/environments";
import { issueEnvironment, refreshIssueLists } from "~/state/issues";
import { serverEnvironment } from "~/state/server";
import { environmentThreadShells, threadEnvironment } from "~/state/threads";
import { useAtomCommand } from "~/state/use-atom-command";
import { useOrchestrationCommand } from "~/state/use-orchestration-command";
import { waitForAtomValue } from "~/state/waitForAtomValue";

import { JiraIcon } from "../Icons";
import { useNavigateToMainApp } from "../sidebar/mainAppLocation";
import { WorkspacePageHeader } from "../WorkspacePageHeader";
import WorkflowThreadPane from "../workflows/WorkflowThreadPane";
import { AutopilotPanel, type TextName } from "./AutopilotPanel";
import { BoardCard, StartCard } from "./BoardCard";
import { DoneDialog, TextDialog } from "./dialogs";
import { JiraDialog } from "./JiraDialog";
import {
  ANSWER_RULES,
  autoIsActive,
  DEFAULT_PROMPT,
  fixPipelineMessage,
  isBusy,
  LANE_NAME,
  LANES,
  PLACEHOLDERS,
  QA_RULES,
  ticketId,
  type Lane,
} from "./logic";
import { CARD, Divider, LANE_ICON, useCardMotion } from "./parts";
import { StartDialog } from "./StartDialog";
import {
  changePending,
  changeStart,
  pendingStore,
  settingsStore,
  useBoardStore,
  viewStore,
} from "./state";
import {
  done,
  threadKey,
  useCards,
  useWaitingStarts,
  useWebhook,
  words,
  type Card,
} from "./useBoard";

type Open =
  | { readonly kind: "message" | "write" | "done"; readonly card: Card }
  | { readonly kind: "text"; readonly name: TextName };

/** Settled threads are many. The newest ones are enough here. */
const DONE_LIMIT = 30;

const TEXTS: Record<TextName, { title: string; about: string; original: string }> = {
  prompt: {
    title: "Default prompt",
    about: "Each ticket that you start gets this text. The board adds the branch and commit rules.",
    original: DEFAULT_PROMPT,
  },
  qaRules: {
    title: "What QA checks",
    about: "The QA agent of Autopilot gets these rules.",
    original: QA_RULES,
  },
  answerRules: {
    title: "What Autopilot can answer",
    about: "The second agent gets these rules when it reads a question.",
    original: ANSWER_RULES,
  },
};

const linkRef = ({ projectId, tracker, host, scope, key }: ThreadIssueLink) => ({
  projectId,
  tracker,
  host,
  scope,
  key,
});

export function BoardPage() {
  const search = useSearch({ from: "/_chat/board" });
  const navigate = useNavigate();
  const leave = useNavigateToMainApp();
  const cards = useCards();
  const projects = useProjects();
  const primary = usePrimaryEnvironmentId();
  const ready = typeof useWebhook("hook") === "string";
  const [view, setView] = viewStore.useValue();
  const [settings, setSettings] = settingsStore.useValue();
  const [pending] = pendingStore.useValue();
  const { jira, picked, start } = useBoardStore();
  const [dialog, setDialog] = useState<Open | null>(null);
  const [over, setOver] = useState<Lane | null>(null);
  /** The lane of the card that the user drags. */
  const [drags, setDrags] = useState<Lane | null>(null);
  const board = useRef<HTMLDivElement>(null);
  useCardMotion(board);

  const { settleThread, unsettleThread } = useThreadActions();
  const startTurn = useOrchestrationCommand(threadEnvironment.startTurn, { reportFailure: false });
  const interrupt = useOrchestrationCommand(threadEnvironment.interruptTurn, {
    reportFailure: false,
  });
  const setState = useAtomCommand(issueEnvironment.setState, { reportFailure: false });
  const answer = useAtomCommand(serverEnvironment.answerWorkflowQuestion, { reportFailure: false });
  const resume = useAtomCommand(serverEnvironment.resumeWorkflowRun, { reportFailure: false });
  const cancel = useAtomCommand(serverEnvironment.cancelWorkflowRun, { reportFailure: false });

  const inProject = (each: { readonly projectId: string }) =>
    view.project === "" || each.projectId === view.project;
  const waiting = useWaitingStarts(cards);
  const working =
    cards.filter((card) => card.lane === "working").length +
    waiting.filter((each) => each.state !== "failed").length;
  const shown = cards.filter(({ thread }) => inProject(thread));
  const needs =
    shown.filter((card) => card.lane === "needs").length +
    waiting.filter((each) => each.state === "failed" && inProject(each)).length;
  const openCard = cards.find(
    ({ thread }) => thread.id === search.thread && thread.environmentId === search.env,
  );
  const title = (projectId: string) => projects.find((project) => project.id === projectId)?.title;
  /** Shows the error of a command. The board shows a success by itself. */
  const run = (label: string, work: Promise<unknown>) =>
    work.catch((error: unknown) => {
      toastManager.add({ type: "error", title: label, description: words(error) });
      throw error;
    });
  const quiet = (label: string, work: Promise<unknown>) => void run(label, work).catch(() => {});

  const send = ({ thread }: Card, text: string) =>
    done(
      startTurn({
        environmentId: thread.environmentId,
        input: {
          threadId: thread.id,
          message: { messageId: newMessageId(), role: "user", text, attachments: [] },
          runtimeMode: thread.runtimeMode,
          interactionMode: thread.interactionMode,
        },
      }),
    );
  const stopAutopilot = async ({ thread, auto }: Card) => {
    for (const item of pending.filter((each) => each.threadId === thread.id))
      changePending(item.id, null);
    if (auto !== undefined && auto.run.endedAt === null)
      await done(
        cancel({
          environmentId: thread.environmentId,
          input: { runId: auto.run.runId, reason: "You stopped Autopilot." },
        }),
      );
  };
  const stop = async (card: Card) => {
    await stopAutopilot(card);
    if (isBusy(card.thread))
      await done(
        interrupt({
          environmentId: card.thread.environmentId,
          input: { threadId: card.thread.id },
        }),
      );
  };
  const finish = async (card: Card, status: string) => {
    const { thread } = card;
    const ref = scopeThreadRef(thread.environmentId, thread.id);
    await stop(card);
    // T3 Code answers a stop before the agent stopped, and it does not settle a thread that works.
    const stopped = await waitForAtomValue({
      registry: appAtomRegistry,
      atom: environmentThreadShells.threadShellAtom(ref),
      predicate: (now) => now === null || !isBusy(now),
      timeoutMs: 20_000,
    });
    if (!stopped) throw new Error("The agent did not stop in 20 seconds. Try again.");
    await done(settleThread(ref) as never);
    const link = thread.issues?.[0];
    if (link === undefined || !status) return;
    await done(
      setState({ environmentId: thread.environmentId, input: { ...linkRef(link), state: status } }),
    );
    refreshIssueLists(thread.environmentId);
  };
  const settle = (card: Card) => {
    const link = card.thread.issues?.[0];
    const status = link === undefined ? "" : settings.doneStatus[`${link.host} ${link.scope}`];
    // The first ticket of a tracker project asks for its status. The answer is a setting.
    if (status === undefined) setDialog({ kind: "done", card });
    else quiet("The card did not go to Done", finish(card, status));
  };
  const unsettle = ({ thread }: Card) =>
    quiet(
      "The card stays in Done",
      done(unsettleThread(scopeThreadRef(thread.environmentId, thread.id)) as never),
    );

  const drop = (lane: Lane, data: DataTransfer) => {
    setOver(null);
    setDrags(null);
    const card = cards.find(({ thread }) => threadKey(thread) === data.getData(CARD));
    if (card === undefined || card.lane === lane) return;
    if (lane === "done") settle(card);
    else if (card.lane === "done") unsettle(card);
    else if (lane === "working") setDialog({ kind: "message", card });
  };
  /** Working gives the agent a message, Done settles the thread. The other lanes only show a state. */
  const takes = (lane: Lane, types: ReadonlyArray<string>) =>
    types.includes(CARD) &&
    drags !== lane &&
    (drags === "done" || lane === "working" || lane === "done");

  const open = (card: Card) =>
    void navigate({
      to: "/board",
      search: { env: card.thread.environmentId, thread: card.thread.id },
    });
  const close = () => void navigate({ to: "/board", search: {} });
  const openJira = () => useBoardStore.setState({ jira: true });

  const closeByKey = useEffectEvent((event: KeyboardEvent) => {
    // A menu, a dialog and a text field use Esc for themselves.
    if (event.key !== "Escape" || event.defaultPrevented || openCard === undefined) return;
    if ((event.target as Element).closest?.("input,textarea,[contenteditable=true]")) return;
    if (document.querySelector("[role=dialog],[role=menu],[role=listbox]") === null) close();
  });
  useEffect(() => {
    window.addEventListener("keydown", closeByKey);
    return () => window.removeEventListener("keydown", closeByKey);
  }, []);

  const cardOf = (card: Card) => {
    const { thread, auto } = card;
    const item = pending.find((each) => each.threadId === thread.id);
    return (
      <BoardCard
        key={threadKey(thread)}
        card={card}
        project={view.project === "" ? title(thread.projectId) : ""}
        open={openCard?.thread.id === thread.id}
        pending={item}
        onDrag={(on) => setDrags(on ? card.lane : null)}
        act={{
          open: () => open(card),
          answer: (choice) =>
            run(
              "The answer did not go to Autopilot",
              done(
                answer({
                  environmentId: thread.environmentId,
                  input: { runId: auto!.run.runId, name: auto!.question!.name, choice },
                }),
              ),
            ),
          write: () => setDialog({ kind: "write", card }),
          message: () => setDialog({ kind: "message", card }),
          fixPipeline: (failed) =>
            run("The agent did not start", send(card, fixPipelineMessage(failed))),
          retry: () => quiet("The agent did not start", send(card, "Continue where you left off.")),
          resume: () =>
            quiet(
              "Autopilot did not continue",
              done(
                resume({ environmentId: thread.environmentId, input: { runId: auto!.run.runId } }),
              ),
            ),
          stop: () => quiet("The agent did not stop", stop(card)),
          settle: () => settle(card),
          unsettle: () => unsettle(card),
          autopilot:
            ready && thread.environmentId === primary
              ? (on) =>
                  on
                    ? pendingStore.write((all) => [
                        ...all.filter((each) => each.threadId !== thread.id),
                        {
                          id: crypto.randomUUID(),
                          threadId: thread.id,
                          environmentId: thread.environmentId,
                          worktree: false,
                          task: "",
                          error: "",
                        },
                      ])
                    : quiet("Autopilot did not stop", stopAutopilot(card))
              : undefined,
          retryAutopilot: () => item && changePending(item.id, { error: "" }),
        }}
      />
    );
  };

  const laneProjects = projects.filter(
    (project) =>
      project.id === view.project || cards.some(({ thread }) => thread.projectId === project.id),
  );
  const startDialog =
    start === null ? null : (
      <StartDialog
        tickets={start}
        free={Math.max(0, settings.agents - working)}
        autopilotReady={ready}
        onClose={() => useBoardStore.setState({ start: null })}
        onStarted={(tickets) => {
          const next = new Map(picked);
          for (const each of tickets) next.delete(ticketId(each));
          // The new cards are on the board, so show it.
          useBoardStore.setState({ picked: next, jira: false, ticket: null });
        }}
      />
    );

  return (
    <SidebarInset className="h-dvh min-h-0 overflow-hidden">
      <div className="flex min-h-0 flex-1 flex-col bg-background">
        <WorkspacePageHeader
          electron={isElectron}
          // No sidebar is at the left, so the header starts at the edge. macOS has its window buttons there.
          className="border-b pl-[max(var(--workspace-gutter-start),var(--workspace-controls-left))]!"
        >
          <Button
            size="xs"
            variant="ghost"
            // The text of the button, not its edge, is in line with the lanes.
            className="-ml-2 shrink-0 [-webkit-app-region:no-drag]"
            title="Show the threads of T3 Code"
            onClick={() => void leave()}
          >
            <ArrowLeftIcon />
            <span>
              Back<span className="max-lg:hidden"> to T3 Code</span>
            </span>
          </Button>
          <span className="h-5 w-px shrink-0 bg-border" />
          <h1 className="text-sm font-medium">Board</h1>
          <Select
            value={view.project}
            onValueChange={(project) => setView({ ...view, project: String(project) })}
          >
            <SelectTrigger
              size="xs"
              className="w-auto min-w-0 [-webkit-app-region:no-drag]"
              aria-label="Project"
            >
              <SelectValue>
                {view.project === "" ? "All projects" : (title(view.project) ?? "All projects")}
              </SelectValue>
            </SelectTrigger>
            <SelectPopup>
              <SelectItem value="">All projects</SelectItem>
              {laneProjects.map((project) => (
                <SelectItem key={project.id} value={project.id}>
                  {project.title}
                </SelectItem>
              ))}
            </SelectPopup>
          </Select>
          <span className="flex-1" />
          <div className="flex items-center gap-2 [-webkit-app-region:no-drag]">
            {needs > 0 ? (
              <span
                className="inline-flex h-6 shrink-0 items-center rounded-md bg-warning-surface whitespace-nowrap px-2 text-xs text-warning-foreground"
                data-needs
              >
                {needs} {needs === 1 ? "needs" : "need"} you
              </span>
            ) : null}
            <AutopilotPanel
              ready={ready}
              active={
                cards.filter(({ auto }) => autoIsActive(auto) || auto?.run.status === "paused")
                  .length
              }
              onText={(name) => setDialog({ kind: "text", name })}
            />
            <Button
              size="xs"
              variant="outline"
              onClick={() => useBoardStore.setState({ start: [] })}
            >
              <PlusIcon />
              New thread
            </Button>
            <Button size="xs" onClick={openJira}>
              <JiraIcon />
              {picked.size === 0 ? "Jira tickets" : `Jira tickets (${picked.size})`}
            </Button>
          </div>
        </WorkspacePageHeader>

        <div className="relative flex min-h-0 flex-1">
          <div
            ref={board}
            className="relative flex min-w-0 flex-1 overflow-x-auto overflow-y-hidden"
            data-board
            onClick={(event) => {
              // A click on an empty place closes the panel.
              if (openCard !== undefined && !(event.target as Element).closest("[data-card],button,a"))
                close();
            }}
          >
            {LANES.map((lane) => {
              // The newest result is the first. The cards that work or wait keep their order.
              const end = ({ thread }: Card) =>
                (lane === "done"
                  ? thread.settledAt
                  : lane === "check" || lane === "mr"
                    ? thread.latestRun?.completedAt
                    : "") ?? "";
              const own = shown
                .filter((card) => card.lane === lane)
                .toSorted((a, b) => end(b).localeCompare(end(a)));
              const list = lane === "done" ? own.slice(0, DONE_LIMIT) : own;
              const queue = waiting.filter(
                (start) =>
                  inProject(start) && lane === (start.state === "failed" ? "needs" : "working"),
              );
              const { Icon, tone } = LANE_ICON[lane];
              return (
                <section
                  key={lane}
                  data-lane={lane}
                  aria-label={LANE_NAME[lane]}
                  onDragOver={(event) => {
                    if (!takes(lane, event.dataTransfer.types)) return;
                    event.preventDefault();
                    setOver(lane);
                  }}
                  onDragLeave={(event) => {
                    if (!event.currentTarget.contains(event.relatedTarget as Node | null))
                      setOver(null);
                  }}
                  onDrop={(event) => {
                    event.preventDefault();
                    drop(lane, event.dataTransfer);
                  }}
                  className={cn(
                    "flex min-w-48 flex-1 basis-0 flex-col border-r border-dashed last:border-r-0",
                    over === lane &&
                      "bg-primary/8 outline-2 -outline-offset-2 outline-ring outline-dashed",
                  )}
                >
                  <h2 className="flex h-10 shrink-0 items-center gap-2 px-3 text-sm font-medium">
                    <Icon className={cn("size-4", tone)} />
                    {LANE_NAME[lane]}
                    <span className="text-xs font-normal text-muted-foreground tabular-nums">
                      {own.length + queue.length}
                    </span>
                    {lane === "working" ? (
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        className="ml-auto"
                        aria-label="Default prompt"
                        title="Default prompt"
                        onClick={() => setDialog({ kind: "text", name: "prompt" })}
                      >
                        <PencilIcon />
                      </Button>
                    ) : null}
                  </h2>
                  <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto px-2 pb-3">
                    {list.map(cardOf)}
                    {queue.map((start) => (
                      <StartCard
                        key={start.threadId}
                        start={start}
                        project={view.project === "" ? title(start.projectId) : ""}
                        onRetry={() => changeStart(start.threadId, { state: "waits", error: "" })}
                        onRemove={() => changeStart(start.threadId, null)}
                      />
                    ))}
                    {lane === "working" ? (
                      <button
                        type="button"
                        onClick={openJira}
                        className="rounded-lg border border-dashed px-3 py-3 text-center text-xs text-muted-foreground hover:border-ring hover:text-foreground"
                      >
                        Add Jira tickets
                      </button>
                    ) : null}
                    {own.length > list.length ? (
                      <p className="px-1 text-center text-xs text-muted-foreground">
                        {own.length - list.length} older threads are in T3 Code.
                      </p>
                    ) : null}
                  </div>
                </section>
              );
            })}
          </div>

          {openCard === undefined ? null : (
            // On top of the lanes, so that they keep their width.
            <aside
              aria-label={openCard.thread.title}
              style={{ width: view.side }}
              className="absolute inset-y-0 right-0 z-30 flex max-w-full bg-background shadow-2xl transition duration-200 ease-out starting:translate-x-8 starting:opacity-0 motion-reduce:transition-none"
            >
              <Divider
                label="Width of the panel"
                width={view.side}
                min={360}
                max={1200}
                onWidth={(width) => setView({ ...view, side: width })}
              />
              <div className="flex min-h-0 min-w-0 flex-1 flex-col">
                <div className="flex shrink-0 items-center gap-1 border-b px-3 py-1.5 text-sm">
                  <span className="min-w-0 flex-1 truncate font-medium">
                    {openCard.thread.title}
                  </span>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label="Open the full thread"
                    title="Open the full thread"
                    onClick={() =>
                      void navigate({
                        to: "/$environmentId/$threadId",
                        params: {
                          environmentId: openCard.thread.environmentId,
                          threadId: openCard.thread.id,
                        },
                      })
                    }
                  >
                    <MaximizeIcon />
                  </Button>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label="Close"
                    title="Close (Esc)"
                    onClick={close}
                  >
                    <XIcon />
                  </Button>
                </div>
                <WorkflowThreadPane
                  key={openCard.thread.id}
                  viaEnvironmentId={openCard.thread.environmentId}
                  threadRef={scopeThreadRef(openCard.thread.environmentId, openCard.thread.id)}
                />
              </div>
            </aside>
          )}
        </div>
      </div>

      {jira ? (
        <JiraDialog>{startDialog}</JiraDialog>
      ) : startDialog !== null ? (
        startDialog
      ) : dialog?.kind === "message" ? (
        <TextDialog
          title="Message to the agent"
          about={dialog.card.thread.title}
          placeholder="What must the agent do now?"
          ok="Send"
          onOk={(text) => send(dialog.card, text)}
          onClose={() => setDialog(null)}
        />
      ) : dialog?.kind === "write" ? (
        <TextDialog
          title="Answer the agent"
          about={dialog.card.thread.title}
          quote={String(
            (dialog.card.auto?.question?.request as { title?: unknown } | undefined)?.title ?? "",
          )}
          placeholder="Your answer"
          ok="Send"
          onOk={(reason) =>
            done(
              answer({
                environmentId: dialog.card.thread.environmentId,
                input: {
                  runId: dialog.card.auto!.run.runId,
                  name: dialog.card.auto!.question!.name,
                  choice: "Write an answer",
                  reason,
                },
              }),
            )
          }
          onClose={() => setDialog(null)}
        />
      ) : dialog?.kind === "done" ? (
        <DoneDialog
          card={dialog.card}
          reference={linkRef(dialog.card.thread.issues![0]!)}
          onOk={(status, always) => {
            const { host, scope } = dialog.card.thread.issues![0]!;
            if (always)
              setSettings((now) => ({
                ...now,
                doneStatus: { ...now.doneStatus, [`${host} ${scope}`]: status },
              }));
            setDialog(null);
            quiet("The card did not go to Done", finish(dialog.card, status));
          }}
          onClose={() => setDialog(null)}
        />
      ) : dialog?.kind === "text" ? (
        <TextDialog
          code
          title={TEXTS[dialog.name].title}
          about={TEXTS[dialog.name].about}
          original={TEXTS[dialog.name].original}
          text={settings[dialog.name]}
          {...(dialog.name === "prompt" ? { names: PLACEHOLDERS } : {})}
          ok="Save"
          onOk={(text) => setSettings((now) => ({ ...now, [dialog.name]: `${text}\n` }))}
          onClose={() => setDialog(null)}
        />
      ) : null}
    </SidebarInset>
  );
}
