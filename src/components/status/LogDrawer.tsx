import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Play, RotateCw, Square, Wrench, X } from "lucide-react";
import clsx from "clsx";
import { errorMessage, ipc, type LogLine, type ServiceId } from "../../lib/ipc";
import { SERVICE_IDS, SERVICE_LABELS, useServicesStore } from "../../store/services";
import { useSetupStore } from "../../store/setup";
import { useUiStore } from "../../store/ui";
import { nextPinned } from "../../lib/pinned";
import { Button } from "../ui/Button";
import { StateIcon } from "./ServiceBadge";

const POLL_INTERVAL_MS = 1000;
/** Matches the number of lines the backend keeps per helper. */
const MAX_LINES = 2000;

/** New lines of one helper's log, fetched while the drawer is open. */
function useServiceLog(service: ServiceId) {
  const [lines, setLines] = useState<LogLine[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    let lastSeq = 0;
    let timer: number | undefined;
    setLines([]);
    setError(null);

    const poll = async () => {
      try {
        const fresh = await ipc.serviceLogs(service, lastSeq);
        if (!active) return;
        if (fresh.length > 0) {
          lastSeq = fresh[fresh.length - 1].seq;
          setLines((current) => [...current, ...fresh].slice(-MAX_LINES));
        }
        setError(null);
      } catch (e) {
        if (active) setError(errorMessage(e));
      }
      if (active) timer = window.setTimeout(poll, POLL_INTERVAL_MS);
    };
    void poll();

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [service]);

  return { lines, error };
}

/** HH:MM:SS in local time, from an RFC 3339 timestamp. */
function clockTime(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? "" : date.toLocaleTimeString([], { hour12: false });
}

export function LogDrawer({ service }: { service: ServiceId }) {
  const status = useServicesStore((s) => s.statuses[service]);
  const start = useServicesStore((s) => s.start);
  const stop = useServicesStore((s) => s.stop);
  const restart = useServicesStore((s) => s.restart);
  const showLogDrawer = useUiStore((s) => s.showLogDrawer);
  const closeLogDrawer = useUiStore((s) => s.closeLogDrawer);
  const showSetup = useSetupStore((s) => s.show);

  const { lines, error } = useServiceLog(service);

  // Follow the log while the view is at the bottom; stay put if the user scrolled up.
  const scroller = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const lastTop = useRef(0);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [lines]);
  useEffect(() => {
    pinned.current = true;
  }, [service]);

  const state = status?.state ?? null;

  return (
    <section
      aria-label={`${SERVICE_LABELS[service]} log`}
      className="flex h-64 flex-shrink-0 flex-col border-t border-zinc-800 bg-zinc-900/60"
    >
      <div className="flex h-9 flex-shrink-0 items-center gap-2 border-b border-zinc-800 px-3">
        <div role="tablist" className="flex items-center gap-1">
          {SERVICE_IDS.map((id) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={id === service}
              onClick={() => showLogDrawer(id)}
              className={clsx(
                "rounded-md px-2 py-0.5 text-[11px] font-medium transition-colors",
                id === service
                  ? "bg-zinc-800 text-zinc-200"
                  : "text-zinc-500 hover:bg-zinc-800/60 hover:text-zinc-300",
              )}
            >
              {SERVICE_LABELS[id]}
            </button>
          ))}
        </div>

        <div className="flex min-w-0 items-center gap-1.5 text-[11px] text-zinc-500">
          <StateIcon state={state} />
          {status?.port != null && <span className="font-mono">port {status.port}</span>}
          {status?.pid != null && <span className="font-mono">pid {status.pid}</span>}
          {status && <span>since {clockTime(status.since)}</span>}
        </div>

        <div className="ml-auto flex items-center gap-1">
          {state === "not_installed" && (
            <Button size="sm" variant="soft" onClick={showSetup}>
              <Wrench size={11} /> Open setup
            </Button>
          )}
          {(state === "stopped" || state === "error") && (
            <Button size="sm" onClick={() => void start(service)}>
              <Play size={11} /> Start
            </Button>
          )}
          {state === "ready" && (
            <Button size="sm" onClick={() => void restart(service)}>
              <RotateCw size={11} /> Restart
            </Button>
          )}
          {(state === "ready" || state === "starting") && (
            <Button size="sm" onClick={() => void stop(service)}>
              <Square size={11} /> Stop
            </Button>
          )}
          <button
            type="button"
            onClick={closeLogDrawer}
            title="Close log"
            aria-label="Close log"
            className="rounded p-1 text-zinc-500 transition-colors hover:bg-zinc-800 hover:text-zinc-300"
          >
            <X size={13} />
          </button>
        </div>
      </div>

      {status?.message && (
        <p
          className={clsx(
            "selectable flex-shrink-0 border-b px-3 py-1.5 text-[11px] leading-relaxed",
            state === "error"
              ? "border-red-800 bg-red-950 text-red-300"
              : "border-yellow-900/60 bg-yellow-950/40 text-yellow-200/90",
          )}
        >
          {status.message}
        </p>
      )}
      {error && (
        <p className="selectable flex-shrink-0 border-b border-red-800 bg-red-950 px-3 py-1.5 text-[11px] text-red-300">
          {error}
        </p>
      )}

      <div
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget;
          pinned.current = nextPinned(pinned.current, el, lastTop.current, 24);
          lastTop.current = el.scrollTop;
        }}
        // No scroll anchoring: dropping old lines from the top would move
        // the view and unpin it from the newest line.
        className="selectable min-h-0 flex-1 overflow-y-auto px-3 py-2 font-mono text-[11px] leading-[1.55] [overflow-anchor:none]"
      >
        {lines.length === 0 ? (
          <p className="font-sans text-zinc-600">Nothing has been logged yet.</p>
        ) : (
          lines.map((line) => (
            <div key={line.seq} className="flex gap-2">
              <span className="flex-shrink-0 text-zinc-600">{clockTime(line.time)}</span>
              <span
                className={clsx(
                  "min-w-0 whitespace-pre-wrap break-words",
                  line.stream === "ember" ? "text-ember-400" : "text-zinc-400",
                )}
              >
                {line.text}
              </span>
            </div>
          ))
        )}
      </div>
    </section>
  );
}
