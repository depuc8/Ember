import { Library } from "lucide-react";
import { PanelHeader } from "../layout/PanelHeader";

export function LibrarySidebar() {
  return (
    <>
      <PanelHeader title="Library" />
      <div className="flex flex-1 flex-col items-center justify-center gap-2 px-6 text-center">
        <Library size={22} className="text-zinc-700" />
        <p className="text-xs text-zinc-400">No libraries yet</p>
        <p className="text-[11px] leading-relaxed text-zinc-600">
          Offline archives you add will be listed here.
        </p>
      </div>
    </>
  );
}
