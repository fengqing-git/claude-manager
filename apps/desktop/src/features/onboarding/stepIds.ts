/** The first-run steps, in order; the Linux download is the last. Each can be resumed from the
 * URL: /welcome?step=… */
export const ONBOARDING_STEPS = ['welcome', 'commands', 'linux'] as const;

export type OnboardingStep = (typeof ONBOARDING_STEPS)[number];

export function parseStep(value: unknown): OnboardingStep {
  return typeof value === 'string' && (ONBOARDING_STEPS as readonly string[]).includes(value)
    ? (value as OnboardingStep)
    : 'welcome';
}
