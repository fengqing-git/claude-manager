import { useEffect, useState } from 'react';

let deliver: ((message: string) => void) | null = null;

/**
 * Tells screen reader users about something that happened elsewhere, such as an account
 * becoming ready. Use sparingly: of an account, only ready, stopped, and failed are announced.
 */
export function announce(message: string): void {
  deliver?.(message);
}

export function LiveRegion() {
  const [message, setMessage] = useState('');
  useEffect(() => {
    deliver = (next) => {
      // Clearing first makes a repeated message announce again.
      setMessage('');
      window.setTimeout(() => setMessage(next), 60);
    };
    return () => {
      deliver = null;
    };
  }, []);
  return (
    <div className="visually-hidden" role="status" aria-live="polite" aria-atomic="true">
      {message}
    </div>
  );
}
