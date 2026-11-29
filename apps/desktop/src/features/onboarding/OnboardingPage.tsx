import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { TrafficLights } from '@/app/TrafficLights';
import { canAnimate, motionDuration } from '@/lib/motion/tokens';
import { detectHost, isWindows } from '@/lib/platform';
import styles from './OnboardingPage.module.css';
import { Stepper } from './Stepper';
import { ONBOARDING_STEPS, type OnboardingStep } from './stepIds';
import { CommandsStep } from './steps/CommandsStep';
import { LinuxStep } from './steps/LinuxStep';
import { WelcomeStep } from './steps/WelcomeStep';
import { useOnboardingFlow } from './useOnboardingFlow';

const STEPS = {
  welcome: WelcomeStep,
  commands: CommandsStep,
  linux: LinuxStep,
} as const;

/** The first run, in the full window. Every step can be left with 「稍後再說」 and resumed. */
export function OnboardingPage() {
  const { t } = useTranslation();
  const flow = useOnboardingFlow();
  const Step = STEPS[flow.step];
  const stage = useRef<HTMLElement>(null);
  // The step just left slides out as the next one slides in, each the way the flow went.
  const [current, setCurrent] = useState(flow.step);
  const [leaving, setLeaving] = useState<OnboardingStep | null>(null);
  const [direction, setDirection] = useState<'forward' | 'back' | null>(null);
  if (current !== flow.step) {
    setCurrent(flow.step);
    setDirection(
      ONBOARDING_STEPS.indexOf(flow.step) > ONBOARDING_STEPS.indexOf(current) ? 'forward' : 'back',
    );
    setLeaving(canAnimate(stage.current) && motionDuration('short') > 0 ? current : null);
  }
  const Leaving = leaving && leaving !== flow.step ? STEPS[leaving] : null;

  useEffect(() => {
    if (!leaving) return;
    const timer = setTimeout(() => setLeaving(null), motionDuration('short') + 40);
    return () => clearTimeout(timer);
  }, [leaving]);

  return (
    <div className={styles.window}>
      {detectHost() === 'browser' && !isWindows() && <TrafficLights floating />}
      <header className={styles.top} data-tauri-drag-region>
        <Stepper className={styles.progress} step={flow.step} steps={flow.steps} />
        <Link className={styles.later} onPress={flow.later}>
          {t('onboarding.later')}
        </Link>
      </header>
      <main ref={stage} className={styles.stage} id="main">
        <div className={styles.steps}>
          {Leaving && leaving && (
            <div
              key={leaving}
              className={styles.slot}
              data-leaving
              data-direction={direction ?? undefined}
              inert
            >
              <Leaving flow={flow} />
            </div>
          )}
          <div key={flow.step} className={styles.slot} data-direction={direction ?? undefined}>
            <Step flow={flow} />
          </div>
        </div>
      </main>
    </div>
  );
}
