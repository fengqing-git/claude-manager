import { create } from 'zustand';

/** An answer the person sent from this window, kept to show it where the question was. */
export interface SentAnswer {
  /** The question's id. */
  question: string;
  text: string;
}

/** Answers sent this session, by task; the question block shows one once its question goes. */
export const useAnswered = create<{ answers: Readonly<Record<string, SentAnswer>> }>()(() => ({
  answers: {},
}));

export function rememberAnswer(job: string, answer: SentAnswer): void {
  useAnswered.setState((state) => ({ answers: { ...state.answers, [job]: answer } }));
}

/** The answer sent for a task, while it has not asked another question. */
export function useSentAnswer(job: string): SentAnswer | null {
  return useAnswered((state) => state.answers[job] ?? null);
}
