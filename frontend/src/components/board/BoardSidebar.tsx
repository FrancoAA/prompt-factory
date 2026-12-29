// On the board page, the sidebar of T3 Code shows the tickets. On all other pages it shows its threads.
import { useMatches } from "@tanstack/react-router";
import type { ReactNode } from "react";

import { isElectron } from "~/env";

import { SidebarChromeFooter, SidebarChromeHeader } from "../sidebar/SidebarChrome";
import { TicketPanel } from "./TicketPanel";

export function BoardSidebar(props: { readonly children: ReactNode }) {
  const onBoard = useMatches({
    select: (matches) => matches.some((match) => match.fullPath === "/board"),
  });
  if (!onBoard) return props.children;
  return (
    <>
      <SidebarChromeHeader isElectron={isElectron} />
      <TicketPanel />
      <SidebarChromeFooter isElectron={isElectron} />
    </>
  );
}
