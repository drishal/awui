// The terminal's wire limits that both sides need to agree on, apart from protocol.ts so the browser's terminal frame can
// import one number without pulling in every request schema.

/** The most characters one write to a terminal may carry (the write route's schema); a larger paste goes in pieces. */
export const TERMINAL_WRITE_MAX = 16_384;
