import { linkedUrl } from "../../../src/web/link-text.js";
import type { Fn, GoldenModule } from "./types.js";
const texts = [
  "https://huggingface.co/ISTA-DASLab/Inkling-2-Mini-GSQ-RCO-GGUF/tree/main", "https://example.com/docs?q=ing",
  "https://example.com).", "https://example.com/foo(bar).", "https://example.com/foo(bar)).", "https://example.com/foo((bar)).", "https://example.com/foo(bar)).!?",
  "https://example.com,", "https://example.com/a.", "https://example.com/a?", "https://example.com/a;", "https://example.com/a:",
  "javascript:alert(1)", "file:///etc/passwd", "https://", "http://", "example.com", "", "https://exa mple.com", "https://example.com]", "https://[::1]/x",
  "HTTP://EXAMPLE.COM:80/a/../b//c/./d?x=a b#f", "https://EXAMPLE.COM:443/x", "http://example.com:80", "https://example.com:444/a",
  "https://λ.example/é?q=hello world#x", "https://münich.example/x", "https://例え.テスト/x", "https://مثال.إختبار/x", "https://☃.net/x",
  "https://example.com\\a\\b", "https://example.com/a%7e", "https://example.com/?a=~", "https://example.com/?a='", "https://example.com/?a=!", "https://example.com/?a=(a)", "https://example.com/?a=$x",
  "https://user:pass@example.com/x", "https://user@example.com", "https://example.com/?x=a+b&y=a%20b", "https://example.com/#frag ment",
  "https://example.com/a b", "https://example.com/a[b]", "https://example.com/a|b", "https://example.com/a^b", "https://example.com/a`b",
  "https://example.com/?x=<unsafe>", "https://example.com/?x={bad}", "https://example.com/?x=[a]",
  "https://127.0.0.1:4783/api/chat?x=1", "http://localhost", "https://0x7f.1/x", "https://256.0.0.1/x", "https://1.2.3.4.5/x",
];
const cases = texts.map((text): [string, unknown[]] => ["linkedUrl", [text]]);
export const golden: GoldenModule = { name: "link-text", fns: { linkedUrl } as unknown as Record<string, Fn>, cases };
