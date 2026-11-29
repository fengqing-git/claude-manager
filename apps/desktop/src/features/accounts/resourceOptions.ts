import { RESOURCE_LIMITS } from '@/lib/validation';

const CPU_CHOICES = [1, 2, 4, 6, 8, 10, 12, 16];
const MEMORY_CHOICES_MIB = [2048, 4096, 6144, 8192, 12_288, 16_384, 24_576, 32_768];
const DISK_CHOICES_GIB = [16, 32, 64, 128, 256, 512, 1024];

function withCurrent(choices: number[], current: number | undefined): number[] {
  const values =
    current !== undefined && !choices.includes(current) ? [...choices, current] : choices;
  return [...values].sort((a, b) => a - b);
}

/** CPU counts the Mac can actually back, plus the current value. */
export function cpuChoices(current?: number): number[] {
  const available = Math.min(
    RESOURCE_LIMITS.cpus.max,
    Math.max(2, typeof navigator !== 'undefined' ? navigator.hardwareConcurrency || 8 : 8),
  );
  return withCurrent(
    CPU_CHOICES.filter((count) => count <= available),
    current,
  );
}

export function memoryChoices(current?: number): number[] {
  return withCurrent(MEMORY_CHOICES_MIB, current);
}

/** Disks only grow, so sizes below the current one are left out. */
export function diskChoices(
  current?: number,
  minimum: number = RESOURCE_LIMITS.diskGib.min,
): number[] {
  return withCurrent(
    DISK_CHOICES_GIB.filter((size) => size >= minimum),
    current,
  );
}

export function gigabytes(mebibytes: number): number {
  return Math.round((mebibytes / 1024) * 10) / 10;
}
