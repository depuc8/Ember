import { Pause, Play, X } from "lucide-react";
import clsx from "clsx";
import { formatBytes } from "../../lib/format";
import type { DownloadInfo, DownloadStatus } from "../../lib/ipc";
import { useDownloadsStore } from "../../store/downloads";
import { IconButton } from "../ui/IconButton";

const STATUS_WORDS: Record<DownloadStatus, string> = {
  connecting: "Connecting…",
  downloading: "Downloading",
  retrying: "Connection lost, retrying…",
  verifying: "Checking the file…",
  paused: "Paused",
  failed: "Failed",
};

/** One unfinished download, with its progress and controls. */
export function DownloadRow({ download }: { download: DownloadInfo }) {
  const pause = useDownloadsStore((s) => s.pause);
  const resume = useDownloadsStore((s) => s.resume);
  const cancel = useDownloadsStore((s) => s.cancel);

  const { status, downloaded_bytes: done, total_bytes: total } = download;
  const running = status !== "paused" && status !== "failed";
  const fraction = total ? Math.min(done / total, 1) : null;

  const amount = total
    ? `${formatBytes(done)} of ${formatBytes(total)}`
    : `${formatBytes(done)} so far`;
  const speed =
    status === "downloading" && download.bytes_per_second !== null
      ? ` · ${formatBytes(download.bytes_per_second)}/s`
      : "";

  return (
    <li className="rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2">
      <div className="flex items-center gap-1">
        <span className="min-w-0 flex-1 truncate text-xs text-zinc-300" title={download.file_name}>
          {download.title}
        </span>
        {running ? (
          <IconButton label="Pause download" onClick={() => void pause(download.id)}>
            <Pause size={12} />
          </IconButton>
        ) : (
          <IconButton label="Resume download" onClick={() => void resume(download.id)}>
            <Play size={12} />
          </IconButton>
        )}
        <IconButton
          label="Cancel download and delete the partial file"
          onClick={() => void cancel(download.id)}
        >
          <X size={12} />
        </IconButton>
      </div>

      <div
        role="progressbar"
        aria-label={`Download progress of ${download.title}`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={fraction === null ? undefined : Math.round(fraction * 100)}
        className="mt-1.5 h-1 overflow-hidden rounded-full bg-zinc-800"
      >
        <div
          className={clsx(
            "h-full rounded-full transition-[width] duration-300",
            status === "failed" ? "bg-red-700" : running ? "bg-ember-500" : "bg-zinc-600",
            fraction === null && running && "animate-ember-pulse",
          )}
          style={{ width: fraction === null ? "100%" : `${fraction * 100}%` }}
        />
      </div>

      <p className="mt-1.5 flex justify-between gap-2 text-[11px] text-zinc-600">
        <span className={status === "failed" ? "text-red-400" : undefined}>
          {STATUS_WORDS[status]}
        </span>
        <span className="font-mono text-[10px]">
          {amount}
          {speed}
        </span>
      </p>
      {download.error && (
        <p className="selectable mt-1 text-[11px] leading-snug text-red-300/90">{download.error}</p>
      )}
    </li>
  );
}
