// The settings of the board: Autopilot, the agents at the same time, and the texts.
import { BotIcon, MinusIcon, PlusIcon } from "lucide-react";
import type { ReactNode } from "react";

import { Button } from "~/components/ui/button";
import { Popover, PopoverPopup, PopoverTitle, PopoverTrigger } from "~/components/ui/popover";
import { Switch } from "~/components/ui/switch";

import { settingsStore } from "./state";

export type TextName = "prompt" | "qaRules" | "answerRules";

function Line(props: {
  readonly label: string;
  readonly hint?: string;
  readonly children: ReactNode;
}) {
  return (
    <div className="flex items-start justify-between gap-4">
      <div className="min-w-0">
        <div className="text-sm">{props.label}</div>
        {props.hint ? <div className="text-xs text-muted-foreground">{props.hint}</div> : null}
      </div>
      <div className="flex shrink-0 items-center gap-1">{props.children}</div>
    </div>
  );
}

function Count(props: {
  readonly label: string;
  readonly value: number;
  readonly min: number;
  readonly max: number;
  readonly onValue: (value: number) => void;
}) {
  const { value, min, max, onValue } = props;
  return (
    <>
      <Button
        size="icon-xs"
        variant="outline"
        aria-label={`Fewer: ${props.label}`}
        disabled={value <= min}
        onClick={() => onValue(value - 1)}
      >
        <MinusIcon />
      </Button>
      <span className="w-6 text-center text-sm tabular-nums" aria-label={props.label}>
        {value}
      </span>
      <Button
        size="icon-xs"
        variant="outline"
        aria-label={`More: ${props.label}`}
        disabled={value >= max}
        onClick={() => onValue(value + 1)}
      >
        <PlusIcon />
      </Button>
    </>
  );
}

export function AutopilotPanel(props: {
  readonly active: number;
  readonly ready: boolean;
  readonly onText: (name: TextName) => void;
}) {
  const [settings, setSettings] = settingsStore.useValue();
  const set = (change: Partial<typeof settings>) => setSettings((now) => ({ ...now, ...change }));
  const edit = (name: TextName, label: string) => (
    <Button size="xs" variant="outline" onClick={() => props.onText(name)}>
      {label}
    </Button>
  );
  const moves = Object.entries(settings.doneStatus);
  return (
    <Popover>
      <PopoverTrigger render={<Button size="xs" variant="outline" />}>
        <BotIcon />
        {props.active === 0
          ? "Autopilot"
          : `Autopilot: ${props.active} ${props.active === 1 ? "thread" : "threads"}`}
      </PopoverTrigger>
      <PopoverPopup align="end" className="w-88">
        <div className="flex flex-col gap-4 p-1">
          <div className="flex flex-col gap-1">
            <PopoverTitle>Autopilot</PopoverTitle>
            <p className="text-xs text-muted-foreground">
              {props.ready
                ? "It checks the work, sends problems back and opens the merge request."
                : "It is not installed. Run scripts/install.sh again."}
            </p>
          </div>
          <Line label="On for new threads" hint="You can change it for each start.">
            <Switch
              aria-label="On for new threads"
              checked={settings.autopilot && props.ready}
              disabled={!props.ready}
              onCheckedChange={(autopilot) => set({ autopilot })}
            />
          </Line>
          <Line
            label="Answer the agent's questions"
            hint={
              settings.answerForMe
                ? "A second agent answers when it is sure. Other questions wait for you."
                : "All questions wait for you."
            }
          >
            <Switch
              aria-label="Answer the agent's questions"
              checked={settings.answerForMe}
              onCheckedChange={(answerForMe) => set({ answerForMe })}
            />
          </Line>
          <Line label="QA rounds" hint={settings.qaRounds === 0 ? "No QA." : "Then it asks you."}>
            <Count
              label="QA rounds"
              value={settings.qaRounds}
              min={0}
              max={5}
              onValue={(qaRounds) => set({ qaRounds })}
            />
          </Line>
          <Line label="Open the merge request" hint="It pushes the branch.">
            <Switch
              aria-label="Open the merge request"
              checked={settings.mergeRequest}
              onCheckedChange={(mergeRequest) => set({ mergeRequest })}
            />
          </Line>
          <Line label="Fix a failed pipeline" hint="Two times. Then it asks you.">
            <Switch
              aria-label="Fix a failed pipeline"
              checked={settings.fixPipeline && settings.mergeRequest}
              disabled={!settings.mergeRequest}
              onCheckedChange={(fixPipeline) => set({ fixPipeline })}
            />
          </Line>
          <div className="flex flex-col gap-3 border-t pt-3">
            <Line label="Agents at the same time" hint="The other tickets wait.">
              <Count
                label="Agents at the same time"
                value={settings.agents}
                min={1}
                max={12}
                onValue={(agents) => set({ agents })}
              />
            </Line>
            {moves.map(([scope, status]) => (
              <Line
                key={scope}
                label={`Done: ${scope.split(" ")[1]}`}
                hint={status ? `The ticket goes to ${status}.` : "The ticket does not move."}
              >
                <Button
                  size="xs"
                  variant="outline"
                  onClick={() =>
                    set({
                      doneStatus: Object.fromEntries(moves.filter(([each]) => each !== scope)),
                    })
                  }
                >
                  Ask again
                </Button>
              </Line>
            ))}
            <div className="flex flex-wrap gap-1.5">
              {edit("prompt", "Default prompt")}
              {edit("qaRules", "What QA checks")}
              {edit("answerRules", "What it can answer")}
            </div>
          </div>
        </div>
      </PopoverPopup>
    </Popover>
  );
}
