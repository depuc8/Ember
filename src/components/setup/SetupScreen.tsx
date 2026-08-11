import { CircleCheck, Flame, FolderOpen, LoaderCircle, RefreshCw, TriangleAlert } from "lucide-react";
import type { SetupItem, SetupItemId } from "../../lib/ipc";
import { useSetupStore } from "../../store/setup";
import { Button } from "../ui/Button";

/** Where each file comes from. Shown as text: Ember does not open web pages. */
const SOURCES: Record<SetupItemId, string> = {
  kiwix_serve: "Part of kiwix-tools: download.kiwix.org/release/kiwix-tools",
  llama_server: "Part of llama.cpp: github.com/ggml-org/llama.cpp/releases",
  model: "Any Gemma model in GGUF format, for example from huggingface.co/ggml-org",
};

/**
 * Shown instead of the workspace while a helper binary or the model is
 * missing. Says exactly which file, and which folder it belongs in.
 */
export function SetupScreen() {
  const report = useSetupStore((s) => s.report);
  const busy = useSetupStore((s) => s.busy);
  const error = useSetupStore((s) => s.error);
  const recheck = useSetupStore((s) => s.recheck);
  const continueWithoutChat = useSetupStore((s) => s.continueWithoutChat);

  const missing = report?.items.filter((item) => !item.ok).length ?? 0;
  const canSkipChat = report != null && report.reader_ready && !report.chat_ready;

  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto flex max-w-2xl flex-col gap-5 px-6 py-10">
        <header className="flex flex-col items-center gap-3 text-center">
          <div className="ember-glow flex h-12 w-12 items-center justify-center rounded-2xl border border-ember-900 bg-ember-950">
            <Flame size={22} className="text-ember-500" />
          </div>
          <div className="space-y-1">
            <h1 className="text-base font-semibold text-zinc-200">Finish setting up Ember</h1>
            <p className="text-xs leading-relaxed text-zinc-500">
              Ember runs two helper programs on this computer and needs a language model.
              {report && missing > 0 && (
                <>
                  {" "}
                  <span className="text-zinc-400">
                    {missing === 1 ? "One file is missing." : `${missing} files are missing.`}
                  </span>
                </>
              )}
            </p>
          </div>
        </header>

        {error && (
          <p className="selectable rounded-lg border border-red-800 bg-red-950 px-3 py-2 text-xs text-red-300">
            {error}
          </p>
        )}

        {report ? (
          <ul className="flex flex-col gap-3">
            {report.items.map((item) => (
              <SetupItemCard key={item.id} item={item} />
            ))}
          </ul>
        ) : (
          !error && (
            <p className="flex items-center justify-center gap-2 text-xs text-zinc-500">
              <LoaderCircle size={13} className="animate-spin" /> Checking for the files…
            </p>
          )
        )}

        <footer className="flex flex-wrap items-center justify-center gap-2">
          <Button variant="primary" disabled={busy != null} onClick={() => void recheck()}>
            <RefreshCw size={13} className={busy === "recheck" ? "animate-spin" : undefined} />
            Re-check
          </Button>
          {canSkipChat && (
            <Button disabled={busy != null} onClick={() => void continueWithoutChat()}>
              Continue without chat
            </Button>
          )}
        </footer>
        {canSkipChat && (
          <p className="text-center text-[11px] text-zinc-600">
            Without chat you can still add libraries and read them. You can come back here from the
            chat panel.
          </p>
        )}
      </div>
    </div>
  );
}

function SetupItemCard({ item }: { item: SetupItem }) {
  const busy = useSetupStore((s) => s.busy);
  const chooseFile = useSetupStore((s) => s.chooseFile);
  const resetFile = useSetupStore((s) => s.resetFile);
  const openFolder = useSetupStore((s) => s.openFolder);
  const working = busy === item.id;

  return (
    <li className="rounded-xl border border-zinc-800 bg-zinc-900 px-4 py-3">
      <div className="flex items-center gap-2">
        {item.ok ? (
          <CircleCheck size={14} className="flex-shrink-0 text-green-500" />
        ) : (
          <TriangleAlert size={14} className="flex-shrink-0 text-yellow-500" />
        )}
        <h2 className="text-sm font-medium text-zinc-200">{item.title}</h2>
        <span
          className={
            item.ok
              ? "rounded bg-green-950 px-1.5 py-0.5 text-[10px] text-green-400"
              : "rounded bg-yellow-950 px-1.5 py-0.5 text-[10px] text-yellow-400"
          }
        >
          {item.ok ? "found" : "missing"}
        </span>
        {item.custom_path && (
          <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-400">
            custom path
          </span>
        )}
      </div>
      <p className="mt-1 text-[11px] leading-relaxed text-zinc-500">{item.purpose}</p>

      {item.ok ? (
        <p className="selectable mt-2 break-all font-mono text-[11px] text-zinc-400">{item.path}</p>
      ) : (
        <div className="mt-2 space-y-2">
          <p className="selectable text-xs text-yellow-200/90">{item.problem}</p>
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 px-3 py-2">
            <p className="text-[11px] text-zinc-500">
              Put <span className="selectable font-mono text-zinc-300">{item.expected_name}</span>{" "}
              in this folder:
            </p>
            <p className="selectable mt-1 break-all font-mono text-[11px] text-zinc-300">
              {item.expected_dir}
            </p>
          </div>
          <p className="selectable text-[11px] text-zinc-600">{SOURCES[item.id]}</p>
        </div>
      )}

      <div className="mt-3 flex flex-wrap items-center gap-2">
        {!item.ok && (
          <Button size="sm" variant="soft" onClick={() => void openFolder(item.id)}>
            <FolderOpen size={11} /> Open folder
          </Button>
        )}
        <Button size="sm" disabled={busy != null} onClick={() => void chooseFile(item.id)}>
          {working && <LoaderCircle size={11} className="animate-spin" />}
          {item.ok ? "Use a different file…" : "Choose file…"}
        </Button>
        {item.custom_path && (
          <Button size="sm" disabled={busy != null} onClick={() => void resetFile(item.id)}>
            Use the default folder
          </Button>
        )}
      </div>
    </li>
  );
}
