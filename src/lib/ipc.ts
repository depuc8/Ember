// Typed access to the Rust backend. The shapes here mirror the serde types
// in src-tauri/src; keep the two in step.

import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type ServiceId = "kiwix" | "llm";

export type ServiceState = "not_installed" | "stopped" | "starting" | "ready" | "error";

export interface ServiceStatus {
  service: ServiceId;
  state: ServiceState;
  port: number | null;
  pid: number | null;
  /** Why the service is in `error` or `not_installed`. */
  message: string | null;
  /** When the state last changed (RFC 3339). */
  since: string;
}

export interface LogLine {
  seq: number;
  time: string;
  stream: "stdout" | "stderr" | "ember";
  text: string;
}

export type SetupItemId = "kiwix_serve" | "llama_server" | "model";

export interface SetupItem {
  id: SetupItemId;
  title: string;
  purpose: string;
  ok: boolean;
  path: string | null;
  expected_name: string;
  expected_dir: string;
  custom_path: string | null;
  problem: string | null;
}

export interface SetupReport {
  items: SetupItem[];
  reader_ready: boolean;
  chat_ready: boolean;
  reader_only: boolean;
}

/** False when the UI is opened in a plain browser, where there is no backend. */
export const hasBackend = isTauri;

export const NO_BACKEND_MESSAGE =
  "The Ember backend is not available: this page is running outside the desktop app.";

/** Commands reject with a plain string; anything else is turned into one. */
export function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

export const ipc = {
  serviceStatuses: () => invoke<ServiceStatus[]>("service_statuses"),
  serviceLogs: (service: ServiceId, after: number) =>
    invoke<LogLine[]>("service_logs", { service, after }),
  startService: (service: ServiceId) => invoke<void>("start_service", { service }),
  stopService: (service: ServiceId) => invoke<void>("stop_service", { service }),
  restartService: (service: ServiceId) => invoke<void>("restart_service", { service }),

  setupReport: () => invoke<SetupReport>("setup_report"),
  recheckSetup: () => invoke<SetupReport>("recheck_setup"),
  /** Resolves to null if the user cancelled the file dialog. */
  chooseSetupFile: (item: SetupItemId) =>
    invoke<SetupReport | null>("choose_setup_file", { item }),
  resetSetupFile: (item: SetupItemId) => invoke<SetupReport>("reset_setup_file", { item }),
  openSetupFolder: (item: SetupItemId) => invoke<void>("open_setup_folder", { item }),
  setReaderOnly: (enabled: boolean) => invoke<SetupReport>("set_reader_only", { enabled }),

  onServiceStatus: (handler: (status: ServiceStatus) => void): Promise<UnlistenFn> =>
    listen<ServiceStatus>("service:status", (event) => handler(event.payload)),
};
