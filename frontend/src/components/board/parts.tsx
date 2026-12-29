// Small parts that more than one screen of the board uses.
import {
  CircleCheckIcon,
  CircleDotDashedIcon,
  EyeIcon,
  GitPullRequestArrowIcon,
  MessageCircleQuestionIcon,
} from "lucide-react";
import { useLayoutEffect, useRef, type RefObject } from "react";

import { cn } from "~/lib/utils";

import type { Lane } from "./logic";

export const LANE_ICON = {
  working: { Icon: CircleDotDashedIcon, tone: "text-info" },
  needs: { Icon: MessageCircleQuestionIcon, tone: "text-warning" },
  check: { Icon: EyeIcon, tone: "text-primary" },
  mr: { Icon: GitPullRequestArrowIcon, tone: "text-success" },
  done: { Icon: CircleCheckIcon, tone: "text-muted-foreground" },
} as const satisfies Record<Lane, unknown>;

/** What a drag carries: the keys of the picked tickets, or the id of one card. */
export const TICKETS = "application/x-board-tickets";
export const CARD = "application/x-board-card";

/** The line at the left of a panel. A drag or the arrow keys change the width of the panel. */
export function Divider(props: {
  readonly label: string;
  readonly width: number;
  readonly min: number;
  readonly max: number;
  readonly onWidth: (width: number) => void;
}) {
  const { width, min, max } = props;
  const set = (next: number) => props.onWidth(Math.round(Math.min(max, Math.max(min, next))));
  const from = useRef<{ x: number; width: number } | null>(null);
  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={props.label}
      aria-valuenow={width}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      onPointerDown={(event) => {
        event.currentTarget.setPointerCapture(event.pointerId);
        from.current = { x: event.clientX, width };
      }}
      onPointerMove={(event) => {
        if (from.current !== null) set(from.current.width + from.current.x - event.clientX);
      }}
      onPointerUp={() => (from.current = null)}
      onLostPointerCapture={() => (from.current = null)}
      onKeyDown={(event) => {
        if (event.key === "ArrowLeft") set(width + 24);
        if (event.key === "ArrowRight") set(width - 24);
      }}
      className={cn(
        "relative z-10 w-px shrink-0 cursor-col-resize touch-none bg-border outline-none",
        "after:absolute after:inset-y-0 after:-left-1 after:w-2.5 hover:bg-ring focus-visible:bg-ring",
      )}
    />
  );
}

/** Cards move from lane to lane: each one goes from its last place to its new place. */
export function useCardMotion(board: RefObject<HTMLElement | null>) {
  const places = useRef(new Map<string, { x: number; y: number; lane: string }>());
  useLayoutEffect(() => {
    const root = board.current;
    if (root === null) return;
    const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const next = new Map<string, { x: number; y: number; lane: string }>();
    const origin = root.getBoundingClientRect();
    for (const card of root.querySelectorAll<HTMLElement>("[data-card]")) {
      const id = card.dataset.card!;
      const box = card.getBoundingClientRect();
      const lane = card.closest<HTMLElement>("[data-lane]")?.dataset.lane ?? "";
      const place = { x: box.x - origin.x + root.scrollLeft, y: box.y - origin.y, lane };
      next.set(id, place);
      const last = places.current.get(id);
      if (still || last === undefined || card.getAnimations().length > 0) continue;
      const [x, y] = [last.x - place.x, last.y - place.y];
      if (Math.abs(x) + Math.abs(y) < 2) continue;
      const from = { transform: `translate(${x}px, ${y}px)` };
      if (last.lane === lane) {
        card.animate([from, { transform: "none" }], { duration: 200, easing: "ease-out" });
        continue;
      }
      // A lane cuts what leaves it, so a copy on top of the board makes the trip.
      const copy = card.cloneNode(true) as HTMLElement;
      delete copy.dataset.card;
      copy.inert = true;
      copy.style.cssText = `position:absolute;left:${place.x}px;top:${place.y}px;width:${box.width}px;z-index:20`;
      root.append(copy);
      card.style.visibility = "hidden";
      copy.animate([from, { transform: "none" }], {
        duration: 420,
        easing: "cubic-bezier(.2,.8,.2,1)",
      }).onfinish = () => {
        copy.remove();
        card.style.visibility = "";
      };
    }
    places.current = next;
  });
}
