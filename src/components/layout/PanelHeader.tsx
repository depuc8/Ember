import type { ReactNode } from "react";

interface PanelHeaderProps {
  title: string;
  /** Controls shown on the right-hand side. */
  children?: ReactNode;
}

/** The small uppercase title row at the top of a side panel. */
export function PanelHeader({ title, children }: PanelHeaderProps) {
  return (
    <div className="flex h-9 flex-shrink-0 items-center justify-between border-b border-zinc-800 px-3">
      <h2 className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500">{title}</h2>
      {children && <div className="flex items-center gap-1">{children}</div>}
    </div>
  );
}
