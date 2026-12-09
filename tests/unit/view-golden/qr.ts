import { encodeQr, formatBits, qrToSvg, qrToTerminal, reedSolomon, versionBits, type QrEcc } from "../../../src/shared/qr.js";
import type { Fn, GoldenModule } from "./types.js";

const texts = [
  "", "awui-invite:1:pair-me", "awui-invite:1:format-copy", "awui-invite:1:determinism", "awui-invite:1:something-else", "awui-invite:1:render",
  "é".repeat(8), "日".repeat(5), "😀 & !*'()/?", "a".repeat(107), "a".repeat(122), "a".repeat(152), "a".repeat(181),
];
const encodeCases: Array<[string, { ecc?: QrEcc }]> = [
  ...texts.map((text) => [text, {}] as [string, { ecc?: QrEcc }]),
  ...(["L", "Q", "H"] as const).map((ecc): [string, { ecc?: QrEcc }] => ["awui-invite:level", { ecc }]),
  ...(["L", "M", "Q", "H"] as const).flatMap((ecc): Array<[string, { ecc?: QrEcc }]> => [[`${ecc} capacity`, { ecc }], ["a".repeat(17), { ecc }]]),
  ["a".repeat(413), {}], ["a".repeat(521), { ecc: "L" }],
];
const matrix = encodeQr("awui-invite:1:render");
const thin = [[true, false, true], [false, true], []];
export const golden: GoldenModule = {
  name: "qr",
  fns: {
    encodeQr: (text: string, options: { ecc?: QrEcc }) => {
      // JSON.stringify turns an oversized input's thrown Error into this serializable equivalent.
      try { return encodeQr(text, options); }
      catch (error) { return { error: error instanceof Error ? error.message : String(error) }; }
    },
    formatBits,
    versionBits,
    reedSolomon: (data: number[], count: number) => reedSolomon(data, count),
    qrToTerminal,
    qrToSvg,
  } as unknown as Record<string, Fn>,
  cases: [
    ...encodeCases.map(([text, options]): [string, unknown[]] => ["encodeQr", [text, options]]),
    ...(["L", "M", "Q", "H"] as const).flatMap((ecc): Array<[string, unknown[]]> => Array.from({ length: 8 }, (_, mask) => ["formatBits", [ecc, mask]])),
    ...[1, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15].map((version): [string, unknown[]] => ["versionBits", [version]]),
    ["reedSolomon", [[32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17], 10]],
    ["reedSolomon", [[1, 2, 3], 0]],
    ["reedSolomon", [[], 10]],
    ["qrToTerminal", [matrix, {}]],
    ["qrToTerminal", [matrix, { quiet: 0 }]],
    ["qrToTerminal", [matrix, { quiet: 5 }]],
    ["qrToTerminal", [[], {}]],
    ["qrToTerminal", [thin, { quiet: 1 }]],
    ["qrToSvg", [matrix, {}]],
    ["qrToSvg", [matrix, { scale: 2, quiet: 1 }]],
    ["qrToSvg", [[], {}]],
    ["qrToSvg", [thin, { scale: 0, quiet: 0 }]],
  ],
};
