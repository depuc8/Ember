// Errors the UI catches go to Ember's log file as well as the console, so
// they can be looked into after the fact.

import { hasBackend, ipc } from "./ipc";

/** Log an error, with whatever detail is known (stacks), to the console and the log file. */
export function reportError(message: string, detail: Array<string | null | undefined> = []) {
  const text = detail.filter(Boolean).join("\n");
  console.error(`ember: ${message}`, text);
  if (hasBackend()) void ipc.reportUiError(message, text || undefined).catch(() => {});
}

/** Report exceptions and promise rejections that nothing else caught. */
export function reportUncaughtErrors() {
  window.addEventListener("error", (event) => {
    const error = event.error as unknown;
    reportError(`Uncaught error: ${event.message}`, [
      error instanceof Error ? error.stack : undefined,
      event.filename ? `${event.filename}:${event.lineno}:${event.colno}` : undefined,
    ]);
  });
  window.addEventListener("unhandledrejection", (event) => {
    const reason = event.reason as unknown;
    reportError(
      `Unhandled rejection: ${reason instanceof Error ? reason.message : String(reason)}`,
      [reason instanceof Error ? reason.stack : undefined],
    );
  });
}
