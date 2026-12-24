export const FAKE_TRANSCRIPT: string;
export const FAKE_SPEECH_WAV: Buffer;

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
  speechCalls: Array<{
    model: string;
    voice: string;
    input: string;
    response_format: string;
    hasAuthorization: boolean;
    contentType: string | null;
  }>;
  close(): Promise<void>;
}>;
