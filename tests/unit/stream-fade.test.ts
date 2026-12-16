import { describe, expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import ReactMarkdown from "react-markdown";
import remarkParse from "remark-parse";
import type { ClassAttributes, HTMLAttributes } from "react";
import type { Element as HastElement, Element, ElementContent, Root, Text } from "hast";
import { fadeStreamingWords } from "../../src/web/stream-fade.js";

const text = (value: string): Text => ({ type: "text", value });
const element = (tagName: string, children: ElementContent[], properties: Element["properties"] = {}): Element => ({ type: "element", tagName, properties, children });
const paragraph = (...children: ElementContent[]) => element("p", children);
const root = (...children: Root["children"]): Root => ({ type: "root", children });

const last = (tree: Root) => tree.children.at(-1) as Element;
const words = (node: Element) => JSON.stringify(node.children);
const textOf = (node: Root | Element): string => node.children.map((child) => child.type === "text" ? child.value : child.type === "element" ? textOf(child) : "").join("");
const marked = (node: Element) => node.children.flatMap((child) => child.type === "element" && child.properties.className?.includes("stream-word") ? [`${child.properties.dataStreamWord}:${child.children.map((part) => part.type === "text" ? part.value : "").join("")}`] : []);

describe("stream word fade", () => {
  it("marks only the newest twelve words, with stable source ordinals", () => {
    const tree = root(paragraph(text("one two three four five six seven eight nine ten eleven twelve thirteen fourteen")));
    fadeStreamingWords(tree);
    expect(marked(last(tree))).toEqual(["2:three", "3:four", "4:five", "5:six", "6:seven", "7:eight", "8:nine", "9:ten", "10:eleven", "11:twelve", "12:thirteen", "13:fourteen"]);
    expect(textOf(tree)).toBe("one two three four five six seven eight nine ten eleven twelve thirteen fourteen");
    expect(last(tree).children[2]).toMatchObject({ type: "element", tagName: "span", properties: { dataStreamWord: "1" }, children: [text("two")] });
    expect((last(tree).children[2] as Element).properties.className).toBeUndefined();
  });

  it("decorates the last block only and keeps code and markup outside its text unchanged", () => {
    const old = paragraph(text("The old block stays ordinary"));
    const code = element("code", [text("never wrap code words")]);
    const link = element("a", [text("a linked word")], { href: "https://example.com?word=unchanged" });
    const tree = root(old, paragraph(text("New words arriving "), element("strong", [text("in bold ")]), link, text(" and "), code));
    fadeStreamingWords(tree);
    expect(words(old)).not.toContain("data-stream-words");
    expect(words(code)).toBe('[{"type":"text","value":"never wrap code words"}]');
    expect(link.properties).toEqual({ href: "https://example.com?word=unchanged" });
    expect(marked(link)).toEqual(["5:a", "6:linked", "7:word"]);
  });

  it("renders the twelve newest fades only in the final block, and no settled markers", () => {
    const prose = "An old paragraph\n\none two three four five six seven eight nine ten eleven twelve thirteen fourteen";
    const output = renderToStaticMarkup(ReactMarkdown({
      // The same parse and attacher path as Markdown.tsx: no direct DOM package is needed.
      remarkPlugins: [remarkParse],
      rehypePlugins: [[() => fadeStreamingWords]],
      children: prose,
      components: { span: ({ node: _node, ...props }: ClassAttributes<HTMLSpanElement> & HTMLAttributes<HTMLSpanElement> & { node?: HastElement }) => createElement("span", props) },
    }));
    expect(output.match(/class="stream-word"/g)).toHaveLength(12);
    expect(output).toContain("<p>An old paragraph</p>");
    expect(output).toContain("<span data-stream-word=\"1\">two</span>");
    expect(output).toContain("<span data-stream-word=\"13\" class=\"stream-word\">fourteen</span>");
    expect(output).not.toContain("data-stream-words");
    expect(output.replace(/<[^>]+>/g, "")).toBe("An old paragraph\none two three four five six seven eight nine ten eleven twelve thirteen fourteen");
    const plain = renderToStaticMarkup(ReactMarkdown({ children: prose }));
    expect(plain).not.toContain("data-stream-word");
    expect(plain).not.toContain("stream-word");
  });

  it("does not walk back into prose when the last block is code", () => {
    const old = paragraph(text("This block is already settled"));
    const tree = root(old, element("pre", [element("code", [text("last words in code")])]));
    fadeStreamingWords(tree);
    expect(words(old)).not.toContain("data-stream-words");
  });
});
