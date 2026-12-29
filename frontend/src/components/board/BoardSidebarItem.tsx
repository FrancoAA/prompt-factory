// The board in the sidebar of T3 Code.
import { useNavigate } from "@tanstack/react-router";
import { KanbanIcon } from "lucide-react";
import type { ComponentType, ReactNode } from "react";

export function BoardSidebarItem(props: {
  readonly Item: ComponentType<{ icon: ReactNode; label: string; onClick: () => void }>;
}) {
  const navigate = useNavigate();
  return (
    <props.Item
      icon={<KanbanIcon />}
      label="Board"
      onClick={() => void navigate({ to: "/board", search: {} })}
    />
  );
}
