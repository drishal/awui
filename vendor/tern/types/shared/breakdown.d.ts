/** Which pile a changed path falls in. */
export type CodeBucket = "source" | "tests" | "generated";
/** The globs that sort paths into the two piles that are not the project's own code, in the other buckets' precedence order. */
export interface BreakdownRules {
    tests: string[];
    generated: string[];
}
/** What a project gets when config.yml says nothing: a file is its tests or generated output only when it says so in its path. */
export declare const DEFAULT_BREAKDOWN_RULES: BreakdownRules;
/** Every bucket, in the order a card lists them. */
export declare const CODE_BUCKETS: readonly CodeBucket[];
/** Whether a project-relative path matches one rule glob. */
export declare function matchesGlob(path: string, glob: string): boolean;
/**
 * The bucket a changed path belongs to: generated first (a generated test file is
 * generated), then tests, then the project's own code.
 */
export declare function bucketOf(path: string, rules?: BreakdownRules): CodeBucket;
/** One changed file as a card reports it: its path, and the lines it gained and lost. */
export interface BreakdownFile {
    path: string;
    added: number;
    removed: number;
    binary?: boolean;
}
/** The lines one bucket holds, and how many files put them there. */
export interface BucketCount {
    bucket: CodeBucket;
    /** Lines added. */
    added: number;
    /** Lines removed. */
    removed: number;
    /** Lines changed either way: what the chip counts. */
    lines: number;
    files: number;
}
/** The split over a card's files, in `CODE_BUCKETS` order, leaving out a bucket with no file in it. */
export declare function breakdown(files: readonly BreakdownFile[], rules?: BreakdownRules): BucketCount[];
/** The bucket's name in a card: "Source", "Tests", "Generated". */
export declare const bucketName: (bucket: CodeBucket) => string;
/** The chip's text: one "Source 320 · Tests 80" part per bucket that has lines, nothing when there is one pile only. */
export declare function breakdownText(counts: readonly BucketCount[]): string | null;
/** The chip's hover text: each bucket's files and both directions, so a card says where its numbers came from. */
export declare function breakdownTitle(counts: readonly BucketCount[], rules?: BreakdownRules): string;
