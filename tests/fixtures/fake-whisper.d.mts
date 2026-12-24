export const FAKE_TRANSCRIPT: string;

export function startFakeWhisper(options?: { port?: number; log?: string }): Promise<{
  url: string;
  calls: Array<{
    bytes: number;
    media: string;
    filename: string;
    model: string;
    language: string | null;
    hasAuthorization: boolean;
  }>;
  close(): Promise<void>;
}>;
