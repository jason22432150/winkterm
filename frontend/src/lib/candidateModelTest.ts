export type CandidateTestStatus = "unknown" | "testing" | "ok" | "failed";

export type CandidateTestModel = {
  id: string;
  status: CandidateTestStatus;
  error?: string;
};

export type CandidateTestOutcome =
  | { status: "ok" }
  | { status: "failed"; error: string }
  | { status: "aborted" };

export function isAbortError(error: unknown): boolean {
  return Boolean(
    error
    && typeof error === "object"
    && "name" in error
    && (error as { name?: string }).name === "AbortError",
  );
}

export function restoreAbortedCandidateModels<T extends CandidateTestModel>(models: T[]): T[] {
  return models.map((model) => (
    model.status === "testing"
      ? { ...model, status: "unknown", error: "" }
      : model
  ));
}

export function shouldContinueCandidateBatch(signal: AbortSignal | null | undefined): boolean {
  return !signal?.aborted;
}

/** A finished or aborted run must not restore or overwrite a newer candidate test. */
export function canWriteCandidateTestResult(
  activeController: AbortController | null,
  controller: AbortController,
): boolean {
  return activeController === controller;
}

export function resolveCandidateTestOutcome(
  error: unknown,
  signal: AbortSignal | null | undefined,
  succeeded: boolean,
): CandidateTestOutcome {
  if (succeeded) {
    return shouldContinueCandidateBatch(signal) ? { status: "ok" } : { status: "aborted" };
  }
  if (isAbortError(error) || !shouldContinueCandidateBatch(signal)) {
    return { status: "aborted" };
  }
  const message = error instanceof Error ? error.message : String(error ?? "");
  return { status: "failed", error: message };
}

export function applyCandidateTestOutcome<T extends CandidateTestModel>(
  models: T[],
  modelId: string,
  outcome: CandidateTestOutcome,
): T[] {
  if (outcome.status === "aborted") {
    return restoreAbortedCandidateModels(models);
  }
  return models.map((model) => (
    model.id === modelId
      ? {
          ...model,
          status: outcome.status,
          error: outcome.status === "failed" ? outcome.error : "",
        }
      : model
  ));
}

export async function runSequentialCandidateTests(options: {
  modelIds: string[];
  signal: AbortSignal;
  testOne: (modelId: string, signal: AbortSignal) => Promise<void>;
  onStart: (modelId: string) => void;
  onOutcome: (modelId: string, outcome: CandidateTestOutcome) => void;
}): Promise<void> {
  for (const modelId of options.modelIds) {
    if (!shouldContinueCandidateBatch(options.signal)) break;
    options.onStart(modelId);
    try {
      await options.testOne(modelId, options.signal);
      const outcome = resolveCandidateTestOutcome(undefined, options.signal, true);
      options.onOutcome(modelId, outcome);
      if (outcome.status === "aborted") break;
    } catch (error) {
      const outcome = resolveCandidateTestOutcome(error, options.signal, false);
      options.onOutcome(modelId, outcome);
      if (outcome.status === "aborted") break;
    }
  }
}
