import { describe, expect, it } from "vitest";
import {
  addressToUrl,
  contentParts,
  contentUrl,
  displayAddress,
  fallbackTitle,
  isPdfUrl,
  readablePath,
  searchUrl,
  withoutHash,
} from "./viewerUrl";

const ORIGIN = "http://127.0.0.1:4100";

describe("contentParts", () => {
  it("splits a viewer URL into book, path and fragment", () => {
    expect(contentParts(`${ORIGIN}/content/wiki_en/A/Water_cycle?x=1#Rain`, ORIGIN)).toEqual({
      bookName: "wiki_en",
      path: "A/Water_cycle?x=1",
      hash: "#Rain",
    });
  });

  it("treats a book's root as an empty path", () => {
    expect(contentParts(`${ORIGIN}/content/wiki_en`, ORIGIN)?.path).toBe("");
  });

  it.each([
    "not a url",
    "http://127.0.0.1:9999/content/wiki_en/A",
    `${ORIGIN}/search?pattern=x`,
    `${ORIGIN}/content/%E0%A4%A/A`,
  ])("rejects %s", (url) => expect(contentParts(url, ORIGIN)).toBeNull());

  it("round-trips through contentUrl", () => {
    const url = contentUrl(ORIGIN, "book name", "A/Page");
    expect(contentParts(url, ORIGIN)).toMatchObject({ bookName: "book name", path: "A/Page" });
  });
});

describe("addressToUrl", () => {
  it("accepts a full viewer address as it is", () => {
    expect(addressToUrl(` ${ORIGIN}/content/b/A `, ORIGIN, [])).toBe(`${ORIGIN}/content/b/A`);
  });

  it("expands book/Article for a known book", () => {
    expect(addressToUrl("wiki/Mount Fuji", ORIGIN, ["wiki"])).toBe(
      `${ORIGIN}/content/wiki/Mount%20Fuji`,
    );
  });

  it("returns null for text that should be a search", () => {
    expect(addressToUrl("volcanoes", ORIGIN, ["wiki"])).toBeNull();
    expect(addressToUrl("   ", ORIGIN, ["wiki"])).toBeNull();
  });
});

describe("small helpers", () => {
  it("builds a search URL with encoded parameters", () => {
    expect(searchUrl(ORIGIN, "b", "ray tracing")).toBe(
      `${ORIGIN}/search?books.name=b&pattern=ray+tracing`,
    );
  });

  it("recognises PDFs by their path only", () => {
    expect(isPdfUrl(`${ORIGIN}/content/b/doc.PDF?x`)).toBe(true);
    expect(isPdfUrl(`${ORIGIN}/content/b/doc?f=a.pdf`)).toBe(false);
    expect(isPdfUrl("nonsense")).toBe(false);
  });

  it("strips fragments", () => {
    expect(withoutHash("a#b#c")).toBe("a");
    expect(withoutHash("a")).toBe("a");
  });

  it("makes paths and addresses readable", () => {
    expect(readablePath("A/Mount_Fuji%20(volcano)")).toBe("A/Mount Fuji (volcano)");
    expect(readablePath("%E0%A4%A")).toBe("%E0%A4%A");
    expect(displayAddress(`${ORIGIN}/content/b/A/S%C3%A3o_Paulo`, ORIGIN)).toBe("b/A/São_Paulo");
    expect(displayAddress("https://example.org/x", ORIGIN)).toBe("https://example.org/x");
  });

  it("falls back to the last path segment for a title", () => {
    expect(fallbackTitle(`${ORIGIN}/content/b/A/Mount_Fuji`)).toBe("Mount Fuji");
    expect(fallbackTitle("http://host.example/")).toBe("host.example");
  });
});
