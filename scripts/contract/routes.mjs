// Generates the HTTP route table used as the contract suite's coverage meter.
// The server has no route manifest, so this reads the Express calls in app.ts
// (and the mesh sub-router). A line-level parser is enough here: every route is
// `app.<method>("<path>", ...)`, sometimes with an array of paths. The flags
// come from the route call itself, so a helper defined beside it cannot mark a
// neighbouring route. The generated JSON is checked in for review.
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "../..");
const sources = [
  { file: "src/server/app.ts", receiver: "app", prefix: "" },
  { file: "src/server/mesh/routes.ts", receiver: "router", prefix: "/api/mesh" },
];

/** End of the route's call expression, ignoring parentheses inside strings and comments. */
function callEnd(text, start) {
  let open = text.indexOf("(", start);
  if (open < 0) return text.length;
  let depth = 0;
  let quote = "";
  for (let i = open; i < text.length; i++) {
    const c = text[i];
    if (quote) {
      if (c === "\\") i++;
      else if (c === quote) quote = "";
      continue;
    }
    if (c === '"' || c === "'" || c === "`") { quote = c; continue; }
    if (c === "/" && text[i + 1] === "/") { i = text.indexOf("\n", i); if (i < 0) return text.length; continue; }
    if (c === "/" && text[i + 1] === "*") { i = text.indexOf("*/", i) + 1; continue; }
    if (c === "(") depth++;
    else if (c === ")" && --depth === 0) return i + 1;
  }
  return text.length;
}

function collect({ file, receiver, prefix }) {
  const full = path.join(root, file);
  const text = readFileSync(full, "utf8");
  const pattern = new RegExp(`\\b${receiver}\\.(get|post|put|patch|delete)\\(\\s*(?:\\[([^\\]]*)\\]|([\`"'])([^\`"']+)\\3)`, "g");
  const hits = [...text.matchAll(pattern)].map((m) => ({
    start: m.index ?? 0,
    method: m[1].toUpperCase(),
    paths: m[2] ? [...m[2].matchAll(/["'`]([^"'`]+)["'`]/g)].map((p) => p[1]) : [m[4]],
  }));
  const found = [];
  for (const hit of hits) {
    const code = text.slice(hit.start, callEnd(text, hit.start));
    // `gitWrite` and `requireThisMachine` are the machine-only helpers; the inline
    // checks name the same 403. `onThisMachine` also reports `launchEditable` on a
    // plain read, so it is not a local_only flag by itself.
    const localOnly = /requireThisMachine\(|gitWrite\(|res\.locals\.local !== true|throw new ChatError\(403, "local_only"/.test(code);
    const first = hit.paths[0] ?? "";
    const guest = /^\/api\/(?:guest|guests\/redeem|page-guest)/.test(first) || /^\/page-guest\//.test(first);
    const sse = code.includes("text/event-stream");
    const body = /\bbody\(|express\.json\(/.test(code);
    const line = text.slice(0, hit.start).split("\n").length;
    for (const route of hit.paths) {
      // app.ts registers the terminal write/resize pair in one loop with a
      // template path; name both wire routes, not the template source text.
      const concrete = route.includes("${action}") ? ["write", "resize"].map((a) => route.replace("${action}", a)) : [route];
      for (const path of concrete) {
        const url = prefix && path === "/" ? `${prefix}/` : `${prefix}${path}`;
        found.push({ method: hit.method, path: url, file, line, localOnly, guest, sse, body });
      }
    }
  }
  return found;
}

// The shell is registered once per asset source (disk or embedded) and one
// GitHub read is registered twice; a route is one wire identity, not two cases.
const seen = new Set();
const routes = sources.flatMap(collect).filter((r) => {
  const key = `${r.method} ${r.path}`;
  if (seen.has(key)) return false;
  seen.add(key);
  return true;
}).sort((a, b) => a.path.localeCompare(b.path) || a.method.localeCompare(b.method));
const out = path.join(root, "tests/contract/routes.gen.json");
writeFileSync(out, `${JSON.stringify({ routes }, null, 2)}\n`);
console.log(`routes: ${routes.length} (${routes.filter((r) => r.localOnly).length} local_only, ${routes.filter((r) => r.sse).length} SSE, ${routes.filter((r) => r.guest).length} guest, ${routes.filter((r) => r.body).length} body) -> ${path.relative(root, out)}`);
