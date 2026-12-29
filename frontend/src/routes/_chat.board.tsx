import { createFileRoute } from "@tanstack/react-router";

import { BoardPage } from "../components/board/BoardPage";

export const Route = createFileRoute("/_chat/board")({
  validateSearch: (raw: Record<string, unknown>): { env?: string; thread?: string } => ({
    ...(typeof raw.env === "string" ? { env: raw.env } : {}),
    ...(typeof raw.thread === "string" ? { thread: raw.thread } : {}),
  }),
  component: BoardPage,
});
