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

export type LibrarySource = "file" | "folder" | "download";

/** One archive in the library. Everything from `book_name` down is reported by kiwix-serve. */
export interface Library {
  /** The UUID from the ZIM header. */
  id: string;
  path: string;
  file_name: string;
  source: LibrarySource;
  added_at: string;
  /** Downloaded by Ember or in one of its folders: may be deleted from disk on removal. */
  managed: boolean;
  file_exists: boolean;
  size_bytes: number | null;
  /** Null until kiwix-serve has served the archive once. */
  book_name: string | null;
  title: string | null;
  description: string | null;
  languages: string[];
  category: string | null;
  creator: string | null;
  publisher: string | null;
  published_at: string | null;
  article_count: number | null;
  media_count: number | null;
  has_fulltext_index: boolean | null;
  metadata_at: string | null;
  /** Why the archive cannot be served, if it cannot. */
  error: string | null;
}

export interface LibraryList {
  libraries: Library[];
  active_id: string | null;
  download_dir: string;
}

export interface AddOutcome {
  added: Library[];
  failed: { path: string; message: string }[];
}

export interface CatalogQuery {
  text: string;
  language: string | null;
  category: string | null;
  start: number;
}

export interface CatalogBook {
  id: string;
  title: string;
  description: string;
  languages: string[];
  name: string;
  flavour: string;
  category: string;
  creator: string;
  publisher: string;
  published_at: string | null;
  article_count: number | null;
  media_count: number | null;
  has_fulltext_index: boolean | null;
  size_bytes: number | null;
  file_name: string;
}

export interface CatalogPage {
  total: number;
  start: number;
  books: CatalogBook[];
}

export interface CatalogFilters {
  languages: { code: string; name: string; count: number | null }[];
  categories: string[];
}

export type DownloadStatus =
  | "connecting"
  | "downloading"
  | "retrying"
  | "verifying"
  | "paused"
  | "failed";

export interface DownloadInfo {
  /** The UUID of the book in the catalog. */
  id: string;
  title: string;
  file_name: string;
  dest_dir: string;
  status: DownloadStatus;
  downloaded_bytes: number;
  total_bytes: number | null;
  bytes_per_second: number | null;
  error: string | null;
}

export interface ViewerInfo {
  /** Origin article URLs are built on, e.g. `http://127.0.0.1:43210`. */
  origin: string;
  /** Whether articles are shown with the dark rendering. */
  dark: boolean;
}

/** A page is identified by the library it is in and its path inside it. */
export interface Bookmark {
  id: number;
  library_id: string;
  path: string;
  title: string;
  created_at: string;
}

export interface HistoryEntry {
  id: number;
  library_id: string;
  path: string;
  title: string;
  visited_at: string;
}

export interface SavedTab {
  library_id: string;
  path: string;
  title: string;
  active: boolean;
}

export type ChatRole = "user" | "assistant";

/** `streaming` while the answer is being written; `stopped` if the user cut it short. */
export type MessageStatus = "complete" | "streaming" | "stopped" | "error";

/** Which libraries answers draw on. */
export type SourceScope = "active" | "all" | "off";

/** How an answer was grounded in the library. */
export type Grounding = "sources" | "none_found" | "unavailable" | "off";

/** A numbered source an answer was given, which it may cite as `[n]`. */
export interface MessageSource {
  number: number;
  library_id: string;
  /** The library's title when the answer was written. */
  library_title: string;
  /** The article's path inside its library, URL-encoded as in links. */
  path: string;
  title: string;
  /** The text the model was given, paragraphs separated by blank lines. */
  excerpt: string;
}

export interface ChatMessage {
  id: number;
  conversation_id: string;
  role: ChatRole;
  content: string;
  status: MessageStatus;
  /** Why the answer failed, when `status` is `error`. */
  error: string | null;
  created_at: string;
  /** For answers: null while sources are being looked for, and for old answers. */
  grounding: Grounding | null;
  sources: MessageSource[];
}

export interface ConversationSummary {
  id: string;
  title: string;
  created_at: string;
  updated_at: string;
  message_count: number;
}

export interface Conversation {
  summary: ConversationSummary;
  messages: ChatMessage[];
}

/** What comes back when a question has been accepted. */
export interface ChatStarted {
  conversation: ConversationSummary;
  question: ChatMessage;
  /** Empty for now; its text arrives as `chat:delta` events. */
  answer: ChatMessage;
}

/** What an answer draws on, sent before its text starts arriving. */
export interface ChatSources {
  conversation_id: string;
  message_id: number;
  grounding: Grounding;
  sources: MessageSource[];
}

/** The next piece of an answer being written. */
export interface ChatDelta {
  conversation_id: string;
  message_id: number;
  text: string;
}

export interface ChatState {
  conversations: ConversationSummary[];
  /** The conversation that was open last time, if it still exists. */
  current: Conversation | null;
  /** The conversation an answer is being written in right now, if any. */
  answering: string | null;
  /** Which libraries answers draw on. */
  scope: SourceScope;
}

/** Settings that tune the model and retrieval. */
export interface Settings {
  /** The model's context window, in tokens. Changing it restarts the model. */
  context_size: number;
  temperature: number;
  top_p: number;
  /** The longest an answer may be, in tokens; at most half the context. */
  max_tokens: number;
  /** The most articles an answer may draw on. */
  max_sources: number;
}

export interface ModelFile {
  path: string;
  file_name: string;
  size_bytes: number | null;
}

export interface SettingsView {
  settings: Settings;
  defaults: Settings;
  context_sizes: number[];
  /** The `.gguf` files in the models folder. */
  models: ModelFile[];
  /** The model in use, if one can be found; it may be outside the folder. */
  model: ModelFile | null;
  models_dir: string;
  setup: SetupReport;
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
  /** Tell the backend the UI has drawn itself, so the window can be shown. */
  frontendReady: () => invoke<void>("frontend_ready"),
  /** Write an error the UI caught to Ember's log file. */
  reportUiError: (message: string, detail?: string) =>
    invoke<void>("report_ui_error", { message, detail: detail ?? null }),
  openLogFolder: () => invoke<void>("open_log_folder"),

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

  listLibraries: () => invoke<LibraryList>("list_libraries"),
  /** Opens a file dialog. Resolves to null if the user cancelled it. */
  addLibraryFiles: () => invoke<AddOutcome | null>("add_library_files"),
  removeLibrary: (id: string, deleteFile: boolean) =>
    invoke<void>("remove_library", { id, deleteFile }),
  setActiveLibrary: (id: string) => invoke<void>("set_active_library", { id }),
  /** Opens a folder dialog. Resolves to the new folder, or null if cancelled. */
  chooseDownloadDir: () => invoke<string | null>("choose_download_dir"),

  catalogSearch: (query: CatalogQuery) => invoke<CatalogPage>("catalog_search", { query }),
  catalogFilters: () => invoke<CatalogFilters>("catalog_filters"),

  listDownloads: () => invoke<DownloadInfo[]>("list_downloads"),
  startDownload: (id: string) => invoke<void>("start_download", { id }),
  pauseDownload: (id: string) => invoke<void>("pause_download", { id }),
  resumeDownload: (id: string) => invoke<void>("resume_download", { id }),
  cancelDownload: (id: string) => invoke<void>("cancel_download", { id }),

  viewerInfo: () => invoke<ViewerInfo>("viewer_info"),
  setViewerDark: (dark: boolean) => invoke<void>("set_viewer_dark", { dark }),
  listBookmarks: () => invoke<Bookmark[]>("list_bookmarks"),
  addBookmark: (libraryId: string, path: string, title: string) =>
    invoke<Bookmark>("add_bookmark", { libraryId, path, title }),
  removeBookmark: (id: number) => invoke<void>("remove_bookmark", { id }),
  listHistory: () => invoke<HistoryEntry[]>("list_history"),
  recordVisit: (libraryId: string, path: string, title: string) =>
    invoke<void>("record_visit", { libraryId, path, title }),
  removeHistoryEntry: (id: number) => invoke<void>("remove_history_entry", { id }),
  clearHistory: () => invoke<void>("clear_history"),
  savedTabs: () => invoke<SavedTab[]>("saved_tabs"),
  saveTabs: (tabs: SavedTab[]) => invoke<void>("save_tabs", { tabs }),
  /** Hand a web or mail address to the system browser. */
  openExternal: (url: string) => invoke<void>("open_external", { url }),

  chatState: () => invoke<ChatState>("chat_state"),
  listConversations: () => invoke<ConversationSummary[]>("list_conversations"),
  openConversation: (id: string) => invoke<Conversation>("open_conversation", { id }),
  startNewChat: () => invoke<void>("start_new_chat"),
  /** Ask in a conversation, or in a new one when `conversationId` is null. */
  sendChatMessage: (conversationId: string | null, text: string, scope: SourceScope) =>
    invoke<ChatStarted>("send_chat_message", { conversationId, text, scope }),
  setChatSources: (scope: SourceScope) => invoke<void>("set_chat_sources", { scope }),
  stopChat: (conversationId: string) => invoke<void>("stop_chat", { conversationId }),
  deleteConversation: (id: string) => invoke<void>("delete_conversation", { id }),

  getSettings: () => invoke<SettingsView>("get_settings"),
  /** Restarts a running model only if its context size changed. */
  saveSettings: (settings: Settings) => invoke<SettingsView>("save_settings", { settings }),
  selectModel: (path: string) => invoke<SettingsView>("select_model", { path }),

  onChatSources: (handler: (sources: ChatSources) => void): Promise<UnlistenFn> =>
    listen<ChatSources>("chat:sources", (event) => handler(event.payload)),
  onChatDelta: (handler: (delta: ChatDelta) => void): Promise<UnlistenFn> =>
    listen<ChatDelta>("chat:delta", (event) => handler(event.payload)),
  /** The final state of an answer, however it ended. */
  onChatFinished: (handler: (message: ChatMessage) => void): Promise<UnlistenFn> =>
    listen<ChatMessage>("chat:finished", (event) => handler(event.payload)),

  onServiceStatus: (handler: (status: ServiceStatus) => void): Promise<UnlistenFn> =>
    listen<ServiceStatus>("service:status", (event) => handler(event.payload)),
  onLibrariesChanged: (handler: () => void): Promise<UnlistenFn> =>
    listen("libraries:changed", () => handler()),
  onDownloadsChanged: (handler: () => void): Promise<UnlistenFn> =>
    listen("downloads:changed", () => handler()),
  onDownloadProgress: (handler: (info: DownloadInfo) => void): Promise<UnlistenFn> =>
    listen<DownloadInfo>("download:progress", (event) => handler(event.payload)),
};
