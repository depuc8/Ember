// Addresses of pages in the viewer. Every page is served by the viewer
// proxy at `<origin>/content/<book name>/<path>`, where the book name is
// the one kiwix-serve gave the archive.

export interface ContentParts {
  bookName: string;
  /** Path inside the book, still URL-encoded, including any query string. */
  path: string;
  /** `#fragment`, or an empty string. */
  hash: string;
}

/** Split a viewer URL into book and path, or null if it is not an article page. */
export function contentParts(url: string, origin: string): ContentParts | null {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  if (parsed.origin !== origin) return null;
  const match = /^\/content\/([^/]+)(?:\/(.*))?$/.exec(parsed.pathname);
  if (!match) return null;
  let bookName: string;
  try {
    bookName = decodeURIComponent(match[1]);
  } catch {
    return null;
  }
  return { bookName, path: (match[2] ?? "") + parsed.search, hash: parsed.hash };
}

/** The address of `path` inside a book. An empty path is the book's home page. */
export function contentUrl(origin: string, bookName: string, path = ""): string {
  return `${origin}/content/${encodeURIComponent(bookName)}/${path}`;
}

/** The full-text (or title) search results page of a book. */
export function searchUrl(origin: string, bookName: string, pattern: string): string {
  const query = new URLSearchParams({ "books.name": bookName, pattern });
  return `${origin}/search?${query.toString()}`;
}

export function isPdfUrl(url: string): boolean {
  try {
    return /\.pdf$/i.test(new URL(url).pathname);
  } catch {
    return false;
  }
}

/** The same address without its `#fragment`. */
export function withoutHash(url: string): string {
  const at = url.indexOf("#");
  return at === -1 ? url : url.slice(0, at);
}

function decoded(text: string): string {
  try {
    return decodeURI(text);
  } catch {
    return text;
  }
}

/** A stored page path made readable, for lists. */
export function readablePath(path: string): string {
  return decoded(path).replace(/_/g, " ");
}

/** What the address bar shows: `book/Article name`, readable rather than encoded. */
export function displayAddress(url: string, origin: string): string {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return url;
  }
  if (parsed.origin !== origin) return url;
  const path = parsed.pathname.replace(/^\/content\//, "").replace(/^\//, "");
  return decoded(path) + decoded(parsed.search) + decoded(parsed.hash);
}

/** A label for a page that has not reported a title: the last part of its path. */
export function fallbackTitle(url: string): string {
  try {
    const parsed = new URL(url);
    const last = parsed.pathname.split("/").filter(Boolean).pop() ?? "";
    return decoded(last).replace(/_/g, " ") || parsed.host;
  } catch {
    return url;
  }
}

/**
 * Turn what was typed into the address bar into a viewer URL, or null if it
 * is not an address (in which case it is treated as a search).
 * Accepted: a full viewer URL, or `book/Article` for a known book.
 */
export function addressToUrl(text: string, origin: string, bookNames: string[]): string | null {
  const typed = text.trim();
  if (!typed) return null;
  if (typed.startsWith(`${origin}/`)) return typed;
  const slash = typed.indexOf("/");
  const book = slash === -1 ? typed : typed.slice(0, slash);
  if (!bookNames.includes(book)) return null;
  const rest = slash === -1 ? "" : typed.slice(slash + 1);
  return `${origin}/content/${encodeURIComponent(book)}/${encodeURI(rest)}`;
}
