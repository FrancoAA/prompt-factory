// One card: a thread of T3 Code, or a thread that waits for its start.
import { readWorkflowQuestion } from "@t3tools/client-runtime/workflows";
import {
  BotIcon,
  CheckIcon,
  EllipsisIcon,
  ExternalLinkIcon,
  GitPullRequestArrowIcon,
  LoaderCircleIcon,
  MessageSquareTextIcon,
  PauseIcon,
  RotateCcwIcon,
  SquareIcon,
  WrenchIcon,
  XIcon,
} from "lucide-react";
import { useState, type ReactNode } from "react";

import { Button } from "~/components/ui/button";
import { Menu, MenuItem, MenuPopup, MenuSeparator, MenuTrigger } from "~/components/ui/menu";
import { useNowMinute } from "~/hooks/useNowMinute";
import { cn } from "~/lib/utils";
import { useEnvironmentQuery } from "~/state/query";
import { serverEnvironment } from "~/state/server";

import { ThreadRowLeadingStatus } from "../ThreadStatusIndicators";
import {
  autoIsActive,
  duration,
  firstSentence,
  fixPipelineLabel,
  isBusy,
  mergeRequests,
  mergeRequestsOnCard,
  pipelineNote,
  questionDetail,
  stepText,
  waitsForWork,
  withoutKey,
  type Auto,
  type MergeRequest,
} from "./logic";
import { CARD } from "./parts";
import type { Pending, Start } from "./state";
import { lastSentence, type Card } from "./useBoard";

const box = "flex flex-col gap-1.5 rounded-lg border bg-card p-2.5 text-sm shadow-xs/5";

/** A small button with a long text gets more lines. T3 Code has a second height for `sm`. */
const wraps = "h-auto min-h-6 max-w-full py-0.5 text-left whitespace-normal sm:h-auto";

const useNow = () => Date.parse(`${useNowMinute()}:00Z`);

/** What the work gave: the result of Autopilot, else the last words of the agent. */
function Result({ card: { thread, auto } }: { readonly card: Card }) {
  // Many finished threads can wait here. Only the ones on the screen read their last message.
  const [seen, setSeen] = useState(false);
  const own = typeof auto?.run.result === "string" ? firstSentence(auto.run.result) : "";
  const { data } = useEnvironmentQuery(
    seen && !own && thread.latestRun !== null
      ? lastSentence({
          environmentId: thread.environmentId,
          input: { threadId: thread.id, run: thread.latestRun.runId },
        })
      : null,
  );
  return (
    <p
      ref={(node) => {
        if (node === null) return;
        const view = new IntersectionObserver(
          (entries) => entries.some((each) => each.isIntersecting) && setSeen(true),
        );
        view.observe(node);
        return () => view.disconnect();
      }}
      dir="auto"
      data-result
      className="line-clamp-2 min-h-px text-xs wrap-anywhere text-muted-foreground"
    >
      {own || data}
    </p>
  );
}

function Key(props: { readonly name: string; readonly url: string }) {
  return (
    <a
      href={props.url}
      target="_blank"
      rel="noreferrer"
      title="Open the ticket in the browser"
      className="inline-flex shrink-0 items-center gap-1 text-xs font-medium text-muted-foreground hover:text-foreground"
    >
      {props.name}
      <ExternalLinkIcon className="size-3 opacity-0 group-hover:opacity-100" />
    </a>
  );
}

export const Chip = (props: { readonly children: ReactNode; readonly title?: string }) => (
  <span
    title={props.title}
    className="inline-flex shrink-0 items-center gap-1 rounded-sm bg-primary/12 px-1 text-xs text-foreground"
  >
    {props.children}
  </span>
);

/** What the user must do: a question with its answers, or a problem. */
function Attention(props: {
  readonly tone: "ask" | "error";
  readonly text: string;
  readonly more?: string | undefined;
  readonly children?: ReactNode;
}) {
  return (
    <div
      data-attention={props.tone}
      className={cn(
        "flex flex-col gap-2 rounded-md border p-2",
        props.tone === "ask"
          ? "border-warning/40 bg-warning-surface"
          : "border-destructive/40 bg-destructive/8",
      )}
    >
      <p className="line-clamp-6 text-sm wrap-anywhere whitespace-pre-wrap">{props.text}</p>
      {props.more ? (
        <p className="line-clamp-6 text-xs wrap-anywhere whitespace-pre-wrap text-muted-foreground">
          {props.more}
        </p>
      ) : null}
      {props.children ? <div className="flex flex-wrap gap-1.5">{props.children}</div> : null}
    </div>
  );
}

/** The steps of the Autopilot run. The card shows the last ones; a click shows all. */
function Steps(props: { readonly card: Card; readonly auto: Auto }) {
  const [all, setAll] = useState(false);
  const now = useNow();
  const detail = useEnvironmentQuery(
    serverEnvironment.workflowRun({
      environmentId: props.card.thread.environmentId,
      input: { runId: props.auto.run.runId },
    }),
  );
  const steps = (detail.data?.steps ?? []).flatMap((step) => {
    const text = stepText(step.name, step.result);
    return text === null || step.kind === "queue" ? [] : [{ ...step, ...text }];
  });
  if (steps.length === 0) return null;
  const shown = all ? steps : steps.slice(-3);
  return (
    <ol className="flex flex-col gap-1 border-t pt-1.5 text-xs text-muted-foreground" data-steps>
      {steps.length > shown.length || all ? (
        <li>
          <button type="button" className="hover:text-foreground" onClick={() => setAll(!all)}>
            {all
              ? "Show fewer steps"
              : `${steps.length - shown.length} more ${steps.length - shown.length === 1 ? "step" : "steps"}`}
          </button>
        </li>
      ) : null}
      {shown.map((step) => (
        <li
          key={step.name}
          className={cn(
            "flex items-center gap-1.5",
            step.status === "running" && "text-foreground",
          )}
        >
          {step.status === "completed" ? (
            <CheckIcon className="size-3.5 shrink-0 text-success-foreground" />
          ) : step.status === "failed" ? (
            <XIcon className="size-3.5 shrink-0 text-destructive-foreground" />
          ) : step.kind === "ask" ? (
            <PauseIcon className="size-3.5 shrink-0 text-warning-foreground" />
          ) : (
            <LoaderCircleIcon className="size-3.5 shrink-0 animate-spin text-info-foreground motion-reduce:animate-none" />
          )}
          <span className="min-w-0 flex-1 truncate" title={step.text}>
            {step.text}
            {step.round !== undefined && step.round > 1 ? (
              <span className="text-muted-foreground"> · round {step.round}</span>
            ) : null}
          </span>
          <span className="shrink-0 tabular-nums">
            {duration(step.startedAt, step.endedAt, now)}
          </span>
        </li>
      ))}
    </ol>
  );
}

function MergeRequestText({ name, text, tone }: MergeRequest) {
  return (
    <span
      className={cn(
        "flex min-w-0 items-center gap-1.5 text-xs",
        tone === "good"
          ? "text-success-foreground"
          : tone === "bad"
            ? "text-destructive-foreground"
            : "text-muted-foreground",
      )}
    >
      <GitPullRequestArrowIcon className="size-3.5 shrink-0" />
      <span className="truncate">
        <span className="font-medium">{name}</span>
        {text ? ` · ${text}` : ""}
      </span>
    </span>
  );
}

/** The newest open merge request. "+2" opens the list of the other open ones. */
function MergeRequests({ first, more }: ReturnType<typeof mergeRequestsOnCard>) {
  if (first === undefined) return null;
  return (
    <div className="flex min-w-0 items-center gap-1.5" data-merge-requests>
      <a href={first.url} target="_blank" rel="noreferrer" className="min-w-0 hover:underline">
        <MergeRequestText {...first} />
      </a>
      {more.length === 0 ? null : (
        <Menu>
          <MenuTrigger
            render={
              <Button
                size="xs"
                variant="ghost"
                aria-label={`${more.length} more open merge ${more.length === 1 ? "request" : "requests"}`}
                className="-my-1 h-5 shrink-0 px-1 text-xs text-muted-foreground"
              />
            }
          >
            +{more.length}
          </MenuTrigger>
          <MenuPopup align="start">
            {more.map((each) => (
              <MenuItem
                key={each.url}
                render={<a href={each.url} target="_blank" rel="noreferrer" />}
              >
                <MergeRequestText {...each} />
              </MenuItem>
            ))}
          </MenuPopup>
        </Menu>
      )}
    </div>
  );
}

/** Its agent gets the work, so the card goes to Working and this button goes away. */
function FixPipeline(props: {
  readonly label: string;
  readonly onFix: () => Promise<unknown>;
}) {
  const [sent, setSent] = useState(false);
  return (
    <Button
      size="xs"
      variant="outline"
      disabled={sent}
      className={cn(wraps, "self-start")}
      data-fix-pipeline
      title="The agent reads the logs, fixes the cause and pushes."
      onClick={() => {
        setSent(true);
        props.onFix().catch(() => setSent(false));
      }}
    >
      <WrenchIcon />
      {props.label}
    </Button>
  );
}

export interface CardActions {
  readonly open: () => void;
  readonly answer: (choice: string) => Promise<unknown>;
  readonly write: () => void;
  readonly message: () => void;
  readonly fixPipeline: (failed: ReadonlyArray<MergeRequest>) => Promise<unknown>;
  readonly retry: () => void;
  readonly resume: () => void;
  readonly stop: () => void;
  readonly settle: () => void;
  readonly unsettle: () => void;
  readonly autopilot: ((on: boolean) => void) | undefined;
  readonly retryAutopilot: () => void;
}

export function BoardCard(props: {
  readonly card: Card;
  readonly project: string | undefined;
  readonly open: boolean;
  readonly pending: Pending | undefined;
  readonly act: CardActions;
  readonly onDrag: (on: boolean) => void;
}) {
  const { card, act, pending } = props;
  const { thread, auto, lane } = card;
  const now = useNow();
  const [sent, setSent] = useState("");
  const link = thread.issues?.[0];
  const active = autoIsActive(auto) || auto?.run.status === "paused";
  const question = auto?.question === undefined ? null : readWorkflowQuestion(auto.question);
  const failed = lane === "needs" && question === null && thread.latestRun?.status === "failed";
  const all = mergeRequests(thread, auto);
  const onCard = mergeRequestsOnCard(all);
  // The agent must be free. In the other lanes it works, asks or failed. Autopilot has its own repairs.
  const toFix =
    (lane === "mr" || lane === "done") && !active && pending === undefined
      ? all.filter((each) => each.fix !== undefined)
      : [];

  return (
    <article
      data-card={thread.id}
      draggable
      onDragStart={(event) => {
        event.dataTransfer.setData(CARD, `${thread.environmentId}:${thread.id}`);
        event.dataTransfer.effectAllowed = "move";
        props.onDrag(true);
      }}
      onDragEnd={() => props.onDrag(false)}
      onClick={(event) => {
        // The buttons and links have their own work. The menu is not a part of the card.
        const target = event.target as Element;
        if (event.currentTarget.contains(target) && target.closest("button,a") === null) act.open();
      }}
      className={cn(
        box,
        "group cursor-pointer hover:border-ring/60",
        lane === "needs" && "border-warning/50",
        lane === "done" && "opacity-75 hover:opacity-100",
        props.open && "border-ring ring-1 ring-ring",
      )}
    >
      <div className="flex min-w-0 items-center gap-1.5">
        {link === undefined ? null : <Key name={link.displayKey} url={link.url} />}
        <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">
          {props.project}
        </span>
        {active || pending !== undefined ? (
          <Chip title="Autopilot">
            <BotIcon className="size-3" />
            Auto
          </Chip>
        ) : null}
        <div className="-my-1 -mr-1">
          <Menu>
            <MenuTrigger
              render={
                <Button
                  size="icon-xs"
                  variant="ghost"
                  aria-label={`Actions for ${thread.title}`}
                  className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100 data-pressed:opacity-100"
                />
              }
            >
              <EllipsisIcon />
            </MenuTrigger>
            <MenuPopup align="end">
              <MenuItem onClick={act.message}>
                <MessageSquareTextIcon />
                Message to the agent
              </MenuItem>
              {isBusy(thread) || active ? (
                <MenuItem onClick={act.stop}>
                  <SquareIcon />
                  Stop
                </MenuItem>
              ) : null}
              {act.autopilot === undefined || lane === "done" ? null : (
                <MenuItem onClick={() => act.autopilot!(!active)}>
                  <BotIcon />
                  {active ? "Stop Autopilot" : "Start Autopilot"}
                </MenuItem>
              )}
              <MenuSeparator />
              {lane === "done" ? (
                <MenuItem onClick={act.unsettle}>
                  <RotateCcwIcon />
                  Take out of Done
                </MenuItem>
              ) : (
                <MenuItem onClick={act.settle}>
                  <CheckIcon />
                  Done
                </MenuItem>
              )}
            </MenuPopup>
          </Menu>
        </div>
      </div>
      <h3 dir="auto" className="line-clamp-3 leading-snug font-medium wrap-anywhere">
        <button
          type="button"
          onClick={act.open}
          className="text-left outline-none focus-visible:underline"
        >
          {withoutKey(thread.title, link?.displayKey)}
        </button>
      </h3>

      {question !== null ? (
        <Attention tone="ask" text={question.title} more={questionDetail(auto!.question!)}>
          {/* The menu of the card has Stop. */}
          {question.choices
            .filter(({ value }) => value !== "Stop Autopilot")
            .map(({ value }, index) => (
              <Button
                key={value}
                size="xs"
                variant={index === 0 ? "default" : "outline"}
                disabled={sent === question.title}
                className={wraps}
                onClick={() => {
                  if (value === "Write an answer") return act.write();
                  setSent(question.title);
                  act.answer(value).catch(() => setSent(""));
                }}
              >
                {value}
              </Button>
            ))}
        </Attention>
      ) : auto?.run.status === "paused" ? (
        <Attention tone="error" text="Autopilot has a problem." more={auto.run.detail ?? undefined}>
          <Button size="xs" variant="outline" onClick={act.resume}>
            <RotateCcwIcon />
            Try again
          </Button>
        </Attention>
      ) : pending?.error ? (
        <Attention tone="error" text="Autopilot did not start." more={pending.error}>
          <Button size="xs" variant="outline" onClick={act.retryAutopilot}>
            <RotateCcwIcon />
            Try again
          </Button>
        </Attention>
      ) : failed ? (
        <Attention
          tone="error"
          text={thread.runtime?.lastError ?? "The agent stopped with an error."}
        >
          <Button size="xs" variant="outline" onClick={act.retry}>
            <RotateCcwIcon />
            Try again
          </Button>
        </Attention>
      ) : lane === "needs" ? (
        <Attention
          tone="ask"
          text={
            thread.hasPendingApprovals
              ? "The agent asks for your approval."
              : "The agent asks a question."
          }
        >
          <Button size="xs" onClick={act.open}>
            Answer
          </Button>
        </Attention>
      ) : null}
      {active && auto !== undefined ? <Steps card={card} auto={auto} /> : null}

      {/* The last words of an agent that waits say what it waits for. */}
      {!active && (lane === "check" || (lane === "working" && waitsForWork(thread))) ? (
        <Result card={card} />
      ) : null}
      <MergeRequests {...onCard} />
      {!active && lane === "mr" && pipelineNote(auto) ? (
        <p className="line-clamp-3 text-xs wrap-anywhere text-muted-foreground" data-note>
          {pipelineNote(auto)}
        </p>
      ) : null}
      {toFix.length === 0 ? null : (
        <FixPipeline
          label={fixPipelineLabel(toFix, onCard.first)}
          onFix={() => act.fixPipeline(toFix)}
        />
      )}
      <div className="flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground">
        {/* With Autopilot, the steps say the state. "Completed" would be only the last message. */}
        {active ? null : <ThreadRowLeadingStatus thread={thread} />}
        <span dir="ltr" className="min-w-0 flex-1 truncate">
          {thread.branch}
        </span>
        <span className="shrink-0 tabular-nums">
          {duration(thread.updatedAt, null, now) || "now"}
        </span>
      </div>
    </article>
  );
}

/** A thread that waits for a free agent, starts now, or did not start. */
export function StartCard(props: {
  readonly start: Start;
  readonly project: string | undefined;
  readonly onRetry: () => void;
  readonly onRemove: () => void;
}) {
  const { start } = props;
  return (
    <article
      data-card={start.threadId}
      className={cn(
        box,
        "group",
        start.state === "failed" ? "border-destructive/50" : "border-dashed",
      )}
    >
      <div className="flex min-w-0 items-center gap-1.5">
        {start.ticket === null ? null : <Key name={start.ticket.key} url={start.ticket.url} />}
        <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">
          {props.project}
        </span>
        {start.state === "starts" || start.state === "started" ? null : (
          <Button
            size="icon-xs"
            variant="ghost"
            className="-my-1 -mr-1"
            aria-label={`Remove ${start.title}`}
            onClick={props.onRemove}
          >
            <XIcon />
          </Button>
        )}
      </div>
      <h3 dir="auto" className="line-clamp-3 leading-snug font-medium wrap-anywhere">
        {withoutKey(start.title, start.ticket?.key)}
      </h3>
      {start.state === "failed" ? (
        <Attention tone="error" text="The thread did not start." more={start.error}>
          <Button size="xs" variant="outline" onClick={props.onRetry}>
            <RotateCcwIcon />
            Try again
          </Button>
        </Attention>
      ) : (
        <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
          {start.state === "waits" ? (
            <PauseIcon className="size-3.5" />
          ) : (
            <LoaderCircleIcon className="size-3.5 animate-spin motion-reduce:animate-none" />
          )}
          {start.state === "waits" ? "Waits for a free agent" : "Starts"}
        </p>
      )}
    </article>
  );
}
