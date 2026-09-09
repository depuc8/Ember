/**
 * Whether a scrolling list should keep following its newest content, after
 * a scroll event.
 *
 * Only a reader moves the view up, so only an upward move unpins it.
 * Judging by distance from the bottom alone goes wrong: a programmatic
 * scroll to the bottom fires its event a frame later, and if the content
 * grew in between, that event looks like the reader is far away.
 */
export function nextPinned(
  pinned: boolean,
  element: { scrollTop: number; scrollHeight: number; clientHeight: number },
  previousTop: number,
  /** How close to the bottom counts as being there, in CSS pixels. */
  slack: number,
): boolean {
  const gap = element.scrollHeight - element.scrollTop - element.clientHeight;
  if (gap < slack) return true;
  if (element.scrollTop < previousTop) return false;
  return pinned;
}
