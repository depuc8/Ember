// The iframes of the open tabs, so a message from a page can be matched to
// its tab and the app can talk back to the bridge script inside each page.

const frames = new Map<string, HTMLIFrameElement>();

export function registerFrame(tabId: string, frame: HTMLIFrameElement | null) {
  if (frame) frames.set(tabId, frame);
  else frames.delete(tabId);
}

/** The tab whose page sent a message, identified by the window it came from. */
export function tabOfWindow(source: MessageEventSource | null): string | null {
  for (const [tabId, frame] of frames) {
    if (frame.contentWindow === source) return tabId;
  }
  return null;
}

type BridgeCommand = { type: "theme"; dark: boolean } | { type: "reload" } | { type: "report" };

/** Send a command to the bridge script in one tab's page. */
export function tellFrame(tabId: string, command: BridgeCommand, origin: string) {
  frames.get(tabId)?.contentWindow?.postMessage({ target: "ember-bridge", ...command }, origin);
}

/** Send a command to the bridge script in every open page. */
export function tellAllFrames(command: BridgeCommand, origin: string) {
  for (const tabId of frames.keys()) tellFrame(tabId, command, origin);
}
