import { ONBOARDING_STEPS, type OnboardingStep } from './stepIds';

export function stepIndex(
  step: OnboardingStep,
  steps: readonly OnboardingStep[] = ONBOARDING_STEPS,
): number {
  return steps.indexOf(step);
}

export function nextStep(
  step: OnboardingStep,
  steps: readonly OnboardingStep[] = ONBOARDING_STEPS,
): OnboardingStep {
  return steps[Math.min(stepIndex(step, steps) + 1, steps.length - 1)] ?? step;
}

export function previousStep(
  step: OnboardingStep,
  steps: readonly OnboardingStep[] = ONBOARDING_STEPS,
): OnboardingStep {
  return steps[Math.max(stepIndex(step, steps) - 1, 0)] ?? 'welcome';
}

/** A step the flow skips (such as a bookmarked Linux download) moves on to the next one. */
export function availableStep(
  step: OnboardingStep,
  steps: readonly OnboardingStep[] = ONBOARDING_STEPS,
): OnboardingStep {
  if (steps.includes(step)) return step;
  const later = ONBOARDING_STEPS.slice(ONBOARDING_STEPS.indexOf(step) + 1);
  return later.find((id) => steps.includes(id)) ?? steps[steps.length - 1] ?? 'welcome';
}

/** Whether 「上一步」 makes sense: not on the first page. */
export function canGoBack(step: OnboardingStep): boolean {
  return step !== 'welcome';
}
