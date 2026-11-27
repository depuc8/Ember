import { describe, expect, it } from "vitest";
import { citedNumber, remarkCitations } from "./citations";

type Node = { type: string; value?: string; url?: string; children?: Node[] };

function paragraph(...children: Node[]): Node {
  return { type: "root", children: [{ type: "paragraph", children }] };
}

function run(tree: Node, numbers: number[]): Node[] {
  remarkCitations({ numbers: new Set(numbers) })(tree as never);
  return tree.children![0].children!;
}

describe("remarkCitations", () => {
  it("turns known markers into links and drops the space before them", () => {
    const out = run(paragraph({ type: "text", value: "Water evaporates [1]." }), [1]);
    expect(out).toEqual([
      { type: "text", value: "Water evaporates" },
      { type: "link", url: "#cite-1", title: null, children: [{ type: "text", value: "1" }] },
      { type: "text", value: "." },
    ]);
  });

  it("splits a combined marker into one link per source", () => {
    const out = run(paragraph({ type: "text", value: "Rain [1, 2]" }), [1, 2]);
    expect(out.filter((n) => n.type === "link").map((n) => n.url)).toEqual(["#cite-1", "#cite-2"]);
  });

  it("leaves markers for sources the answer does not have", () => {
    const out = run(paragraph({ type: "text", value: "See [3] and [1]" }), [1]);
    expect(out[0]).toEqual({ type: "text", value: "See [3] and" });
    expect(out[1].url).toBe("#cite-1");
  });

  it("does not put links inside existing links or code", () => {
    const link: Node = { type: "link", url: "x", children: [{ type: "text", value: "a [1]" }] };
    const code: Node = { type: "inlineCode", value: "arr[1]" };
    const out = run(paragraph(link, code), [1]);
    expect(out).toEqual([link, code]);
  });

  it("does nothing when the answer has no sources", () => {
    const text = { type: "text", value: "Plain [1]" };
    expect(run(paragraph(text), [])).toEqual([text]);
  });
});

describe("citedNumber", () => {
  it("reads the number of a citation link", () => {
    expect(citedNumber("#cite-4")).toBe(4);
  });

  it.each([undefined, "#cite-", "#cite-0", "#cite-1.5", "https://example.org"])(
    "rejects %s",
    (href) => expect(citedNumber(href)).toBeNull(),
  );
});
