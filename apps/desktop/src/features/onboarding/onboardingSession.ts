import type { OnboardingStep } from './stepIds';
import { parseStep } from './stepIds';

// 「稍後再說」 leaves onboarding unfinished so it resumes at the next launch, but it
// must not come back while this window stays open.
let deferred = false;

const STEP_KEY = 'cm:onboarding-step';
// Left by releases whose flow created an account; cleared with the rest.
const ACCOUNT_KEY = 'cm:onboarding-account';

export function deferOnboarding(): void {
  deferred = true;
}

export function isOnboardingDeferred(): boolean {
  return deferred;
}

/** Starts the first-run flow over from the beginning, as after removing all data. */
export function restartOnboarding(): void {
  deferred = false;
  clearOnboardingProgress();
}

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Resuming is a convenience; without storage the flow starts over.
  }
}

/** Where to resume the first-run flow. */
export function storedStep(): OnboardingStep {
  return parseStep(read(STEP_KEY));
}

export function rememberStep(step: OnboardingStep): void {
  write(STEP_KEY, step);
}

export function clearOnboardingProgress(): void {
  write(STEP_KEY, null);
  write(ACCOUNT_KEY, null);
}
