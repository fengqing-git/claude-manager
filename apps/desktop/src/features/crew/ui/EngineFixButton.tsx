import type { ReactNode } from 'react';
import { Button } from 'react-aria-components';
import { useInstanceById } from '@/ipc/queries';
import type { ClaudeEngine, InstanceId, InstanceView } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { useEngineFix } from '../useEngineFix';
import styles from './EngineFixButton.module.css';
import { TalkButton } from './TalkButton';

interface FixProps {
  engine: ClaudeEngine;
  /** `pill` sits in a line; `primary` is the way on of a panel. */
  look?: 'pill' | 'primary';
  onDone?: () => void;
  className?: string;
  /** In its place when the account needs nothing it knows of. */
  fallback?: ReactNode;
}

/** What the person does once before an account can work: 授權, or a sign-in. */
export function EngineFixButton({ account, ...props }: FixProps & { account: InstanceId }) {
  const view = useInstanceById(account);
  return view ? <FixButton {...props} view={view} /> : null;
}

function FixButton({
  view,
  engine,
  look = 'pill',
  onDone,
  className,
  fallback = null,
}: FixProps & { view: InstanceView }) {
  const fix = useEngineFix(view, engine, onDone);
  if (!fix) return fallback;
  if (look === 'primary') {
    return (
      <TalkButton variant="primary" aria-label={fix.name} className={className} onPress={fix.run}>
        {fix.label}
      </TalkButton>
    );
  }
  return (
    <Button
      className={classNames(styles.pill, className)}
      data-no-drag=""
      aria-label={fix.name}
      onPress={fix.run}
    >
      {fix.label}
    </Button>
  );
}
