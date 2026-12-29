// The small dialogs: a message to an agent, the end of a ticket, and the texts that the user can change.
import type { IssueRef } from "@t3tools/contracts/issue";
import { useRef, useState } from "react";

import { Button } from "~/components/ui/button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "~/components/ui/dialog";
import { Textarea } from "~/components/ui/textarea";

import { words } from "./BoardWorker";
import { Check, Field, StatusSelect } from "./StartDialog";
import type { Card } from "./useBoard";

/** A dialog with one text. It stays open and shows the error when the work fails. */
export function TextDialog(props: {
  readonly title: string;
  readonly about: string;
  readonly quote?: string;
  readonly placeholder?: string;
  readonly text?: string;
  readonly ok: string;
  /** Shows "Original text", which puts this text back. */
  readonly original?: string;
  /** Names that a click puts in the text. */
  readonly names?: ReadonlyArray<readonly [string, string]>;
  readonly code?: boolean;
  readonly onOk: (text: string) => Promise<unknown> | void;
  readonly onClose: () => void;
}) {
  const [text, setText] = useState(props.text ?? "");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const area = useRef<HTMLDivElement>(null);
  const ok = async () => {
    if (!text.trim() || busy) return;
    setBusy(true);
    setError("");
    try {
      await props.onOk(text.trim());
      props.onClose();
    } catch (cause) {
      setError(words(cause));
      setBusy(false);
    }
  };
  const put = (name: string) => {
    const field = area.current?.querySelector("textarea");
    const [from, to] = [field?.selectionStart ?? text.length, field?.selectionEnd ?? text.length];
    setText(`${text.slice(0, from)}{{${name}}}${text.slice(to)}`);
    field?.focus();
  };
  return (
    <Dialog open onOpenChange={(open) => !open && props.onClose()}>
      <DialogPopup
        className={props.code ? "max-w-2xl" : "max-w-md"}
        onKeyDown={(event) => {
          if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) void ok();
        }}
      >
        <DialogHeader>
          <DialogTitle>{props.title}</DialogTitle>
          <DialogDescription className="wrap-anywhere">{props.about}</DialogDescription>
        </DialogHeader>
        <DialogPanel>
          {props.quote ? (
            <p className="border-l-2 border-warning pl-3 text-sm whitespace-pre-wrap">
              {props.quote}
            </p>
          ) : null}
          <div ref={area}>
            <Textarea
              autoFocus
              value={text}
              aria-label={props.title}
              placeholder={props.placeholder}
              spellCheck={!props.code}
              onChange={(event) => setText(event.target.value)}
              className={
                props.code
                  ? "max-h-[50vh] min-h-64 overflow-y-auto [&_textarea]:font-mono [&_textarea]:text-xs"
                  : "min-h-24"
              }
            />
          </div>
          {props.names ? (
            <div className="flex flex-wrap gap-1.5">
              {props.names.map(([name, help]) => (
                <Button
                  key={name}
                  size="xs"
                  variant="outline"
                  title={help}
                  onClick={() => put(name)}
                >
                  {`{{${name}}}`}
                </Button>
              ))}
            </div>
          ) : null}
          {error ? <p className="text-sm text-destructive-foreground">{error}</p> : null}
        </DialogPanel>
        <DialogFooter>
          {props.original === undefined ? null : (
            <Button
              variant="ghost"
              className="sm:mr-auto"
              disabled={text === props.original}
              onClick={() => setText(props.original!)}
            >
              Original text
            </Button>
          )}
          <Button variant="outline" onClick={props.onClose}>
            Cancel
          </Button>
          <Button disabled={busy || !text.trim()} onClick={() => void ok()}>
            {props.ok}
          </Button>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}

/** The first drop on Done of a tracker project: which status does the ticket get? */
export function DoneDialog(props: {
  readonly card: Card;
  readonly reference: IssueRef;
  readonly onOk: (status: string, always: boolean) => void;
  readonly onClose: () => void;
}) {
  const link = props.card.thread.issues![0]!;
  const [status, setStatus] = useState("");
  const [always, setAlways] = useState(true);
  return (
    <Dialog open onOpenChange={(open) => !open && props.onClose()}>
      <DialogPopup className="max-w-md">
        <DialogHeader>
          <DialogTitle>Settle {link.displayKey}</DialogTitle>
          <DialogDescription>{link.title}</DialogDescription>
        </DialogHeader>
        <DialogPanel>
          <Field label="Move the ticket to">
            <StatusSelect
              ticket={{ environmentId: props.card.thread.environmentId }}
              reference={props.reference}
              value={status}
              onValue={setStatus}
            />
          </Field>
          <Check
            checked={always}
            onChecked={setAlways}
            label={`Do the same for all ${link.scope} tickets`}
            hint="You can change it with the Autopilot button."
          />
        </DialogPanel>
        <DialogFooter>
          <Button variant="outline" onClick={props.onClose}>
            Cancel
          </Button>
          <Button autoFocus onClick={() => props.onOk(status, always)}>
            Settle
          </Button>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}
