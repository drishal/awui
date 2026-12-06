export interface Reply {
  status: number;
  headers: Record<string, string | string[] | undefined>;
  rawHeaders: string[];
  bytes: Buffer;
  text: string;
  json<T = any>(): T;
}

export interface SendOptions {
  method?: string;
  headers?: Record<string, string>;
  body?: unknown;
  timeout?: number;
  maxBytes?: number;
  raw?: boolean;
}

export interface SseEvent { event: string; data: string; id: string }

export function send(baseUrl: string, path: string, options?: SendOptions): Promise<Reply>;
export function stream(baseUrl: string, path: string, options?: { headers?: Record<string, string>; timeout?: number; maxEvents?: number; onEvent?: (event: SseEvent) => "stop" | void; maxBytes?: number }): Promise<{ status: number; headers: Record<string, string | string[] | undefined>; events: SseEvent[] }>;
export class CookieJar {
  cookies: Map<string, string>;
  apply(res: Reply): this;
  header(): string;
}
export function client(baseUrl: string, jar?: CookieJar): {
  jar: CookieJar;
  request(path: string, options?: SendOptions): Promise<Reply>;
  get(path: string, options?: SendOptions): Promise<Reply>;
  post(path: string, body: unknown, options?: SendOptions): Promise<Reply>;
  put(path: string, body: unknown, options?: SendOptions): Promise<Reply>;
  patch(path: string, body: unknown, options?: SendOptions): Promise<Reply>;
  delete(path: string, options?: SendOptions): Promise<Reply>;
};
