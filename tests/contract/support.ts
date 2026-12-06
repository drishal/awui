// Shared helpers for the HTTP contract cases. `cover` appends the route a case
// actually drove; the last test file compares that log with the generated route
// table and todo.json. A case that fails before its assertion is not covered.
import { appendFileSync, readFileSync } from "node:fs";
import path from "node:path";

export interface Route {
  method: string;
  path: string;
  file: string;
  line: number;
  localOnly: boolean;
  guest: boolean;
  sse: boolean;
  body: boolean;
}

export function routes(): Route[] {
  const file = path.resolve(import.meta.dirname, "routes.gen.json");
  return (JSON.parse(readFileSync(file, "utf8")) as { routes: Route[] }).routes;
}

export const routeId = (route: Route): string => `${route.method} ${route.path}`;

export function cover(method: string, path: string): void {
  const file = process.env.AWUI_CONTRACT_COVERAGE;
  if (!file) throw new Error("AWUI_CONTRACT_COVERAGE is not set; run npm run test:contract");
  appendFileSync(file, `${JSON.stringify({ method, path })}\n`);
}

export function coverRoute(route: Route): void {
  cover(route.method, route.path);
}

/** Fill `:param` placeholders with values a route's guard rejects before its handler runs. */
export function fill(route: string, values: Record<string, string> = {}): string {
  return route.replace(/:([A-Za-z_][A-Za-z0-9_]*)/g, (_, name: string) => values[name] ?? "missing");
}
