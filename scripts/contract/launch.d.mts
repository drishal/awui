export interface ContractTarget {
  baseUrl: string;
  port: number;
  target: "ts" | "rust" | "external";
  external?: boolean;
  stateDir: string | null;
  configDir: string | null;
  logFile?: string;
  health: { ok: boolean; build: string; pressure?: unknown };
  env: Record<string, string>;
  stop(): Promise<void>;
}

export interface LaunchOptions {
  host?: string;
  harnesses?: string;
  heartbeatMs?: number;
  env?: Record<string, string>;
}

export function freePort(): Promise<number>;
export function launchServer(options?: LaunchOptions): Promise<ContractTarget>;
