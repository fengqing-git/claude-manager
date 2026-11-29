import { useNavigate } from '@tanstack/react-router';
import { useEffect } from 'react';
import { isOnboardingDeferred, storedStep } from '@/features/onboarding/onboardingSession';
import { usePreferences } from '@/ipc/queries';

/** Sends a first launch to the welcome flow until it is finished or put off. */
export function useOnboardingRedirect(): void {
  const navigate = useNavigate();
  const { data: preferences } = usePreferences();
  const needsOnboarding = preferences?.onboardingDone === false;
  useEffect(() => {
    if (needsOnboarding && !isOnboardingDeferred()) {
      void navigate({ to: '/welcome', search: { step: storedStep() }, replace: true });
    }
  }, [needsOnboarding, navigate]);
}
