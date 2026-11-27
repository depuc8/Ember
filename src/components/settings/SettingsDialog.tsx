import type { ReactNode } from "react";
import { CircleCheck, LoaderCircle, TriangleAlert } from "lucide-react";
import clsx from "clsx";
import { formatBytes } from "../../lib/format";
import { ipc, type SetupItem } from "../../lib/ipc";
import { maxAnswerFor, useSettingsStore } from "../../store/settings";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

const ANSWER_LENGTHS = [256, 512, 1024, 2048, 4096, 8192];

const SELECT =
  "rounded-xl border border-zinc-700 bg-zinc-800 px-2 py-1.5 text-xs text-zinc-200 outline-none " +
  "focus:border-ember-600 focus:ring-1 focus:ring-ember-600/30";

export function SettingsDialog() {
  const view = useSettingsStore((s) => s.view);
  const draft = useSettingsStore((s) => s.draft);
  const draftModel = useSettingsStore((s) => s.draftModel);
  const saving = useSettingsStore((s) => s.saving);
  const error = useSettingsStore((s) => s.error);
  const close = useSettingsStore((s) => s.close);
  const edit = useSettingsStore((s) => s.edit);
  const pickModel = useSettingsStore((s) => s.pickModel);
  const restoreDefaults = useSettingsStore((s) => s.restoreDefaults);
  const save = useSettingsStore((s) => s.save);
  const chooseFile = useSettingsStore((s) => s.chooseFile);

  const changed =
    draft !== null &&
    view !== null &&
    (draftModel !== null || JSON.stringify(draft) !== JSON.stringify(view.settings));
  const restarts =
    draft !== null &&
    view !== null &&
    (draftModel !== null || draft.context_size !== view.settings.context_size);
  const isDefault = draft !== null && view !== null && JSON.stringify(draft) === JSON.stringify(view.defaults);
  const selectedModel = draftModel ?? view?.model?.path ?? null;

  return (
    <Modal title="Settings" onClose={close} className="h-[82vh] w-[36rem] max-w-full">
      {error && (
        <p className="selectable flex-shrink-0 border-b border-red-800 bg-red-950 px-4 py-2 text-xs text-red-300">
          {error}
        </p>
      )}

      {!view || !draft ? (
        <p className="flex flex-1 items-center justify-center gap-2 text-xs text-zinc-500">
          <LoaderCircle size={13} className="animate-spin" /> Loading settings…
        </p>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto px-4 py-4">
          <Section title="Model">
            {view.models.length === 0 && !view.model ? (
              <p className="text-xs text-zinc-500">
                No <span className="font-mono">.gguf</span> model was found in{" "}
                <span className="selectable font-mono text-zinc-400">{view.models_dir}</span>.
              </p>
            ) : (
              <ul role="radiogroup" aria-label="Model" className="flex flex-col gap-1">
                {[...view.models, ...(view.model && !view.models.some((m) => m.path === view.model?.path) ? [view.model] : [])].map(
                  (model) => (
                    <li key={model.path}>
                      <label
                        className={clsx(
                          "flex cursor-pointer items-center gap-2 rounded-lg border px-3 py-2 text-xs transition-colors",
                          selectedModel === model.path
                            ? "border-ember-700 bg-ember-900/40 text-ember-100"
                            : "border-zinc-800 text-zinc-300 hover:bg-zinc-800/60",
                        )}
                      >
                        <input
                          type="radio"
                          name="model"
                          checked={selectedModel === model.path}
                          onChange={() => pickModel(model.path)}
                          className="accent-ember-600"
                        />
                        <span className="min-w-0 flex-1 truncate font-mono text-[11px]" title={model.path}>
                          {model.file_name}
                        </span>
                        {model.size_bytes !== null && (
                          <span className="flex-shrink-0 text-[10px] text-zinc-500">{formatBytes(model.size_bytes)}</span>
                        )}
                        {model.path === view.model?.path && (
                          <span className="flex-shrink-0 rounded bg-zinc-800 px-1.5 py-px text-[10px] text-zinc-400">
                            in use
                          </span>
                        )}
                      </label>
                    </li>
                  ),
                )}
              </ul>
            )}
            <div className="mt-2 flex flex-wrap items-center gap-2">
              <Button size="sm" onClick={() => void chooseFile("model")}>
                Choose a file elsewhere…
              </Button>
              <span className="text-[10px] text-zinc-600">Models go in {view.models_dir}</span>
            </div>

            <Field
              label="Context size"
              hint="How much text the model can consider at once, in tokens. Larger needs more memory."
            >
              <select
                value={draft.context_size}
                onChange={(e) => edit({ context_size: Number(e.target.value) })}
                aria-label="Context size"
                className={SELECT}
              >
                {view.context_sizes.map((size) => (
                  <option key={size} value={size}>
                    {size.toLocaleString("en-US")} tokens
                  </option>
                ))}
              </select>
            </Field>
          </Section>

          <Section title="Answers">
            <Slider
              label="Temperature"
              hint="Lower is more focused and repeatable, higher more varied."
              value={draft.temperature}
              min={0}
              max={1.5}
              step={0.05}
              onChange={(temperature) => edit({ temperature })}
            />
            <Slider
              label="Top p"
              hint="Only the most likely words, adding up to this share, are considered."
              value={draft.top_p}
              min={0.05}
              max={1}
              step={0.05}
              onChange={(top_p) => edit({ top_p })}
            />
            <Field label="Longest answer" hint="At most half the context size.">
              <select
                value={draft.max_tokens}
                onChange={(e) => edit({ max_tokens: Number(e.target.value) })}
                aria-label="Longest answer"
                className={SELECT}
              >
                {ANSWER_LENGTHS.filter((n) => n <= maxAnswerFor(draft.context_size)).map((n) => (
                  <option key={n} value={n}>
                    {n.toLocaleString("en-US")} tokens
                  </option>
                ))}
              </select>
            </Field>
            <Slider
              label="Sources per answer"
              hint="The most articles an answer may draw on."
              value={draft.max_sources}
              min={1}
              max={10}
              step={1}
              digits={0}
              onChange={(max_sources) => edit({ max_sources })}
            />
          </Section>

          <Section title="Helper programs" note="Changes here apply right away.">
            {view.setup.items
              .filter((item) => item.id !== "model")
              .map((item) => (
                <HelperRow key={item.id} item={item} />
              ))}
          </Section>

          <Section title="Troubleshooting">
            <Field
              label="Ember's log"
              hint="What Ember noticed going wrong, kept between runs. Attach it to a bug report."
            >
              <Button size="sm" onClick={() => void ipc.openLogFolder().catch(() => {})}>
                Open log folder
              </Button>
            </Field>
          </Section>
        </div>
      )}

      <div className="flex flex-shrink-0 items-center gap-2 border-t border-zinc-700/60 px-4 py-3">
        <Button size="sm" onClick={restoreDefaults} disabled={!draft || isDefault}>
          Restore defaults
        </Button>
        {restarts && <span className="text-[10px] text-yellow-500/90">Saving restarts the model.</span>}
        <div className="ml-auto flex gap-2">
          <Button onClick={close} disabled={saving}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void save()} disabled={!changed || saving}>
            {saving && <LoaderCircle size={12} className="animate-spin" />}
            Save
          </Button>
        </div>
      </div>
    </Modal>
  );
}

function Section({ title, note, children }: { title: string; note?: string; children: ReactNode }) {
  return (
    <section className="mb-6 last:mb-0">
      <div className="mb-2 flex items-baseline justify-between gap-2">
        <h3 className="text-[10px] font-semibold uppercase tracking-widest text-zinc-500">{title}</h3>
        {note && <span className="text-[10px] text-zinc-600">{note}</span>}
      </div>
      <div className="flex flex-col gap-3">{children}</div>
    </section>
  );
}

function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4">
      <div className="min-w-0">
        <p className="text-xs text-zinc-300">{label}</p>
        {hint && <p className="text-[10px] leading-snug text-zinc-600">{hint}</p>}
      </div>
      <div className="flex-shrink-0">{children}</div>
    </div>
  );
}

interface SliderProps {
  label: string;
  hint?: string;
  value: number;
  min: number;
  max: number;
  step: number;
  digits?: number;
  onChange: (value: number) => void;
}

function Slider({ label, hint, value, min, max, step, digits = 2, onChange }: SliderProps) {
  return (
    <Field label={label} hint={hint}>
      <span className="flex items-center gap-2">
        <input
          type="range"
          min={min}
          max={max}
          step={step}
          value={value}
          aria-label={label}
          onChange={(e) => onChange(Number(e.target.value))}
          className="w-36 accent-ember-600"
        />
        <span className="w-9 text-right font-mono text-[11px] text-zinc-300">{value.toFixed(digits)}</span>
      </span>
    </Field>
  );
}

function HelperRow({ item }: { item: SetupItem }) {
  const chooseFile = useSettingsStore((s) => s.chooseFile);
  const resetFile = useSettingsStore((s) => s.resetFile);

  return (
    <div className="rounded-lg border border-zinc-800 px-3 py-2">
      <div className="flex items-center gap-2">
        {item.ok ? (
          <CircleCheck size={12} className="text-green-500" />
        ) : (
          <TriangleAlert size={12} className="text-yellow-500" />
        )}
        <span className="text-xs text-zinc-200">{item.title}</span>
        {item.custom_path && (
          <span className="rounded bg-zinc-800 px-1.5 py-px text-[10px] text-zinc-400">custom path</span>
        )}
        <span className="ml-auto flex gap-1.5">
          <Button size="sm" onClick={() => void chooseFile(item.id)}>
            Choose…
          </Button>
          {item.custom_path && (
            <Button size="sm" onClick={() => void resetFile(item.id)}>
              Use default folder
            </Button>
          )}
        </span>
      </div>
      <p className="selectable mt-1 break-all font-mono text-[10px] text-zinc-500">
        {item.ok ? item.path : item.problem}
      </p>
    </div>
  );
}
