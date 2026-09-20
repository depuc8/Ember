// Turning the model's citation markers, `[1]` or `[1, 2]`, into links.
//
// This works on the Markdown syntax tree, so markers inside code or inside
// existing links are left alone. Only numbers that belong to the answer's
// own sources become links; anything else stays as the model wrote it.

/** The parts of a Markdown syntax tree node this needs. */
interface MdNode {
  type: string;
  value?: string;
  url?: string;
  title?: string | null;
  children?: MdNode[];
}

/** Where a citation link points: `#cite-<n>`. */
export const CITATION_PREFIX = "#cite-";

const MARKER = /\[(\d{1,3}(?:\s*,\s*\d{1,3})*)\]/g;

/** A remark plugin: `[[remarkCitations, { numbers }]]`. */
export function remarkCitations(options: { numbers: ReadonlySet<number> }) {
  return (tree: MdNode) => {
    if (options.numbers.size > 0) walk(tree, options.numbers);
  };
}

function walk(node: MdNode, numbers: ReadonlySet<number>) {
  // A citation inside a link would be a link inside a link.
  if (!node.children || node.type === "link" || node.type === "linkReference") return;
  const children: MdNode[] = [];
  for (const child of node.children) {
    if (child.type === "text" && child.value) {
      children.push(...split(child.value, numbers));
    } else {
      walk(child, numbers);
      children.push(child);
    }
  }
  node.children = children;
}

function split(text: string, numbers: ReadonlySet<number>): MdNode[] {
  const nodes: MdNode[] = [];
  let last = 0;
  for (const match of text.matchAll(MARKER)) {
    const cited = match[1].split(",").map((n) => Number(n.trim()));
    if (!cited.every((n) => numbers.has(n))) continue;
    const at = match.index ?? 0;
    // "water [1]." reads better as "water¹." than "water ¹.".
    const before = text.slice(last, at).replace(/ $/, "");
    if (before) nodes.push({ type: "text", value: before });
    for (const n of cited) {
      nodes.push({
        type: "link",
        url: `${CITATION_PREFIX}${n}`,
        title: null,
        children: [{ type: "text", value: String(n) }],
      });
    }
    last = at + match[0].length;
  }
  if (last === 0) return [{ type: "text", value: text }];
  if (last < text.length) nodes.push({ type: "text", value: text.slice(last) });
  return nodes;
}

/** The source number a citation link points at, or null if it is not one. */
export function citedNumber(href: string | undefined): number | null {
  if (!href?.startsWith(CITATION_PREFIX)) return null;
  const n = Number(href.slice(CITATION_PREFIX.length));
  return Number.isInteger(n) && n > 0 ? n : null;
}
