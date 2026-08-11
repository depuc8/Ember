import { CircleCheck, LoaderCircle, TriangleAlert } from "lucide-react";
import clsx from "clsx";
import type { ServiceId, ServiceState, ServiceStatus } from "../../lib/ipc";
import { SERVICE_LABELS } from "../../store/services";

const STATE_WORDS: Record<ServiceState, string> = {
  ready: "ready",
  starting: "starting",
  error: "error",
  stopped: "stopped",
  not_installed: "not installed",
};

export function StateIcon({ state }: { state: ServiceState | null }) {
  switch (state) {
    case "ready":
      return <CircleCheck size={12} className="text-green-500" />;
    case "starting":
      return <LoaderCircle size={12} className="animate-spin text-yellow-500" />;
    case "error":
      return <TriangleAlert size={12} className="text-red-500" />;
    case "not_installed":
      return <TriangleAlert size={12} className="text-yellow-500" />;
    default:
      return <span className="status-dot" />;
  }
}

/** What the badge says on hover: the state, and the reason when there is one. */
function describe(service: ServiceId, status: ServiceStatus | null): string {
  const name = SERVICE_LABELS[service];
  if (!status) return `${name}: waiting for status`;
  const words = STATE_WORDS[status.state];
  const where = status.port ? ` on port ${status.port}` : "";
  const why = status.message ? `\n${status.message}` : "";
  return `${name}: ${words}${where}${why}\nClick to show the log.`;
}

interface ServiceBadgeProps {
  service: ServiceId;
  status: ServiceStatus | null;
  active: boolean;
  onClick: () => void;
}

/** Live health of one helper in the status bar. Clicking opens its log. */
export function ServiceBadge({ service, status, active, onClick }: ServiceBadgeProps) {
  return (
    <button
      type="button"
      onClick={onClick}
      title={describe(service, status)}
      aria-pressed={active}
      className={clsx(
        "flex items-center gap-1.5 rounded-md border px-2 py-0.5 text-[11px] transition-colors",
        "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ember-600/60",
        active
          ? "border-zinc-600 bg-zinc-700/70 text-zinc-200"
          : "border-zinc-700/50 bg-zinc-800/60 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-300",
      )}
    >
      <StateIcon state={status?.state ?? null} />
      <span>{SERVICE_LABELS[service]}</span>
      <span className="text-zinc-500">{status ? STATE_WORDS[status.state] : "…"}</span>
      {status?.port != null && <span className="font-mono text-zinc-500">:{status.port}</span>}
    </button>
  );
}
