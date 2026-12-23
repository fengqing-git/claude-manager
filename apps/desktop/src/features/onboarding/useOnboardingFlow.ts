import { useNavigate, useSearch } from '@tanstack/react-router';
import { useCallback, useEffect } from 'react';
import { useUpdatePreferences } from '@/ipc/mutations';
import { availableStep, canGoBack, nextStep, previousStep } from './flow';
import { clearOnboardingProgress, deferOnboarding, rememberStep } from './onboardingSession';
import { ONBOARDING_STEPS, type OnboardingStep, parseStep } from './stepIds';

/** The current step from the URL, and the moves between steps. */
export function useOnboardingFlow() {
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as { step?: unknown };
  const steps = ONBOARDING_STEPS;
  const step = availableStep(parseStep(search.step), steps);
  const updatePreferences = useUpdatePreferences();

  useEffect(() => rememberStep(step), [step]);

  const go = useCallback(
    (target: OnboardingStep) => void navigate({ to: '/welcome', search: { step: target } }),
    [navigate],
  );

  return {
    step,
    steps,
    go,
    next: () => go(nextStep(step, steps)),
    back: () => go(previousStep(step, steps)),
    canGoBack: canGoBack(step),
    /** 「稍後再說」: on to where the app opens, and pick up here at the next launch. */
    later: () => {
      deferOnboarding();
      void navigate({ to: '/' });
    },
    /** Marks onboarding done, then goes wherever the last step leads. */
    finish: (then: () => void) => {
      updatePreferences.mutate(
        { onboardingDone: true },
        {
          onSuccess: () => {
            clearOnboardingProgress();
            then();
          },
        },
      );
    },
    isFinishing: updatePreferences.isPending,
  };
}
