import { describe, expect, it } from "vitest";
import { formatBytes, formatMonth, languageList, languageName } from "./format";
import { nextPinned } from "./pinned";

describe("formatBytes", () => {
  it.each([
    [0, "0 B"],
    [1023, "1023 B"],
    [1024, "1.0 KB"],
    [14.2 * 1024 * 1024, "14.2 MB"],
    [150 * 1024 ** 3, "150 GB"],
    [5 * 1024 ** 5, "5120 TB"],
  ])("%d bytes is %s", (bytes, text) => expect(formatBytes(bytes)).toBe(text));
});

describe("dates and languages", () => {
  it("formats a month in UTC and ignores invalid dates", () => {
    expect(formatMonth("2026-07-31T23:30:00Z")).toBe("Jul 2026");
    expect(formatMonth("garbage")).toBe("");
  });

  it("names languages and summarises long lists", () => {
    expect(languageName("fra")).toBe("French");
    expect(languageList(["eng", "fra", "deu", "spa"])).toBe("English, French +2");
  });
});

describe("nextPinned", () => {
  const at = (scrollTop: number) => ({ scrollTop, scrollHeight: 1000, clientHeight: 200 });

  it("pins at the bottom", () => expect(nextPinned(false, at(795), 0, 10)).toBe(true));
  it("unpins on an upward scroll", () => expect(nextPinned(true, at(400), 500, 10)).toBe(false));
  it("stays pinned when content grew under a downward scroll", () =>
    expect(nextPinned(true, at(500), 400, 10)).toBe(true));
});
