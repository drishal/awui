import { z } from "zod";
export declare const MAX_PLAN_TASKS = 16;
export declare const MAX_PLAN_WORKERS = 4;
export declare const MAX_PLAN_WRITE_SCOPES = 64;
export declare const planTaskIdSchema: z.ZodString;
export declare const workerTaskSchema: z.ZodObject<{
    id: z.ZodString;
    prompt: z.ZodString;
    harness: z.ZodOptional<z.ZodString>;
    model: z.ZodOptional<z.ZodString>;
    title: z.ZodOptional<z.ZodString>;
    dependsOn: z.ZodDefault<z.ZodArray<z.ZodString>>;
    writeScope: z.ZodDefault<z.ZodArray<z.ZodString>>;
    isolation: z.ZodOptional<z.ZodLiteral<"worktree">>;
}, z.core.$strict>;
export declare const workerProposalSchema: z.ZodObject<{
    title: z.ZodString;
    tasks: z.ZodArray<z.ZodObject<{
        id: z.ZodString;
        prompt: z.ZodString;
        harness: z.ZodOptional<z.ZodString>;
        model: z.ZodOptional<z.ZodString>;
        title: z.ZodOptional<z.ZodString>;
        dependsOn: z.ZodDefault<z.ZodArray<z.ZodString>>;
        writeScope: z.ZodDefault<z.ZodArray<z.ZodString>>;
        isolation: z.ZodOptional<z.ZodLiteral<"worktree">>;
    }, z.core.$strict>>;
    maxParallel: z.ZodNumber;
}, z.core.$strict>;
export declare const workerPlanSchema: z.ZodObject<{
    title: z.ZodString;
    tasks: z.ZodArray<z.ZodObject<{
        id: z.ZodString;
        prompt: z.ZodString;
        harness: z.ZodOptional<z.ZodString>;
        model: z.ZodOptional<z.ZodString>;
        title: z.ZodOptional<z.ZodString>;
        dependsOn: z.ZodDefault<z.ZodArray<z.ZodString>>;
        writeScope: z.ZodDefault<z.ZodArray<z.ZodString>>;
        isolation: z.ZodOptional<z.ZodLiteral<"worktree">>;
    }, z.core.$strict>>;
    maxParallel: z.ZodNumber;
    id: z.ZodString;
    status: z.ZodEnum<{
        cancelled: "cancelled";
        done: "done";
        draft: "draft";
        failed: "failed";
        review: "review";
        running: "running";
    }>;
    createdAt: z.ZodNumber;
    updatedAt: z.ZodNumber;
    note: z.ZodNullable<z.ZodString>;
    taskIds: z.ZodRecord<z.ZodString, z.ZodString>;
}, z.core.$strict>;
export type WorkerTask = z.infer<typeof workerTaskSchema>;
export type WorkerPlan = z.infer<typeof workerPlanSchema>;
