import { isWorking } from '@/features/team/jobState';
import type { Methods } from '../methods';
import type { TeamImage, TeamInput, TeamJob, TeamSteered } from '../types';
import type { MockRuntime } from './runtime';
import type { HeldMessage, MockRuns } from './teamRuns';
import type { MockTranscripts } from './teamTranscript';
import { acknowledge, type Flavor } from './transcripts/genericRun';
import { delivery } from './transcripts/kit';

const MAX_IMAGE_BYTES = 8 * 1024 * 1024;
const MAX_IMAGES = 5;
const MAX_MESSAGE_BYTES = 32 * 1024;
/** Images wait this many at most for a message to carry them. */
const MAX_HELD_IMAGES = 50;
const THUMBNAIL_EDGE = 160;
/** A live helper's program takes a message at once and reads it at its next step. */
const SENT_MS = 350;
const DELIVERED_MS = 1400;
const ACK_MS = 600;

export interface SteerHost {
  readonly runtime: MockRuntime;
  readonly transcripts: MockTranscripts;
  readonly runs: MockRuns;
  find(job: string): TeamJob;
  inputOf(job: TeamJob): TeamInput;
  flavorOf(job: TeamJob): Flavor;
  /** Pauses the run when its step ends, then goes on with the messages it holds. */
  interrupt(job: TeamJob): void;
  /** Makes sure the run under way gets to its end, where held messages wait. */
  keepRunning(job: TeamJob): void;
}

type Handlers = {
  'team.addImage': (
    params: Methods['team.addImage']['params'],
  ) => Promise<Methods['team.addImage']['result']>;
  'team.steer': (params: Methods['team.steer']['params']) => TeamSteered;
};

function sniff(bytes: Uint8Array): string | null {
  const ascii = (from: number, to: number) => String.fromCharCode(...bytes.subarray(from, to));
  if (bytes[0] === 0x89 && ascii(1, 4) === 'PNG') return 'image/png';
  if (bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return 'image/jpeg';
  if (ascii(0, 4) === 'GIF8') return 'image/gif';
  if (ascii(0, 4) === 'RIFF' && ascii(8, 12) === 'WEBP') return 'image/webp';
  return null;
}

/** Width and height from the header, where the format puts them plainly. */
function dimensions(bytes: Uint8Array, mediaType: string): { width?: number; height?: number } {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (mediaType === 'image/png' && bytes.length >= 24) {
    return { width: view.getUint32(16), height: view.getUint32(20) };
  }
  if (mediaType === 'image/gif' && bytes.length >= 10) {
    return { width: view.getUint16(6, true), height: view.getUint16(8, true) };
  }
  return {};
}

/** A small PNG where the page can draw one; else the image itself while it is small. */
async function thumbnail(bytes: Uint8Array, mediaType: string, data: string) {
  if (typeof createImageBitmap === 'function' && typeof OffscreenCanvas === 'function') {
    try {
      const bitmap = await createImageBitmap(new Blob([bytes as BlobPart], { type: mediaType }));
      const scale = Math.min(1, THUMBNAIL_EDGE / Math.max(bitmap.width, bitmap.height));
      const canvas = new OffscreenCanvas(
        Math.max(1, Math.round(bitmap.width * scale)),
        Math.max(1, Math.round(bitmap.height * scale)),
      );
      canvas.getContext('2d')?.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
      const png = await canvas.convertToBlob({ type: 'image/png' });
      const url = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onerror = () => reject(reader.error);
        reader.onload = () => resolve(String(reader.result));
        reader.readAsDataURL(png);
      });
      return { url, width: bitmap.width, height: bitmap.height };
    } catch {
      // Not decodable here: fall through to the plain answer.
    }
  }
  return { url: data.length <= 200_000 ? `data:${mediaType};base64,${data}` : undefined };
}

/** Messages from the user to a helper (`team.steer`) and the photos they carry. */
export class MockSteering {
  private readonly images = new Map<string, { job: string; image: TeamImage }>();
  private serial = 0;

  constructor(private readonly host: SteerHost) {}

  handlers(): Handlers {
    return {
      'team.addImage': ({ job, data }) => this.addImage(this.host.find(job), data),
      'team.steer': ({ job, message, images, when }) =>
        this.steer(this.host.find(job), message, images ?? [], when ?? 'now'),
    };
  }

  private fail(message: string): never {
    return this.host.runtime.fail('invalid_request', message);
  }

  private async addImage(job: TeamJob, data: string) {
    if (data.length > Math.ceil(MAX_IMAGE_BYTES / 3) * 4 + 4) this.fail('the image is over 8 MiB');
    let binary: string;
    try {
      binary = atob(data);
    } catch {
      return this.fail('the image is not base64');
    }
    const bytes = Uint8Array.from(binary, (character) => character.charCodeAt(0));
    if (bytes.length > MAX_IMAGE_BYTES) this.fail('the image is over 8 MiB');
    const mediaType = sniff(bytes) ?? this.fail('only PNG, JPEG, GIF and WebP images are taken');
    const shown = await thumbnail(bytes, mediaType, data);
    const image: TeamImage = {
      mediaType,
      ...dimensions(bytes, mediaType),
      ...(shown.url ? { thumbnail: shown.url } : {}),
      ...('width' in shown ? { width: shown.width, height: shown.height } : {}),
    };
    this.serial += 1;
    const id = `img-${job.id}-${this.serial}`;
    this.images.set(id, { job: job.id, image });
    for (const old of this.images.keys()) {
      if (this.images.size <= MAX_HELD_IMAGES) break;
      this.images.delete(old);
    }
    return { id, image: structuredClone(image) };
  }

  private steer(job: TeamJob, message: string, ids: readonly string[], when: string): TeamSteered {
    const text = message.trim();
    if (new TextEncoder().encode(text).length > MAX_MESSAGE_BYTES) {
      this.fail('the message is over 32 KiB');
    }
    if (ids.length > MAX_IMAGES) this.fail('a message carries 5 images at most');
    const images = ids.map((id) => {
      const held = this.images.get(id);
      if (held?.job !== job.id) this.fail(`image ${id} was not added to this task`);
      return held.image;
    });
    if (text === '' && images.length === 0) this.fail('the message is empty');
    const input = this.host.inputOf(job);
    const isRunning = isWorking(job.state);
    if (!isRunning && !input.canContinue) {
      this.fail(
        `cannot send a message to a task that is ${job.cleaned ? 'cleaned up' : job.state}`,
      );
    }
    for (const id of ids) this.images.delete(id);
    this.serial += 1;
    const held: HeldMessage = { id: `msg-${job.id}-${this.serial}`, text };
    this.host.transcripts.append(job.id, [
      { kind: 'message', from: 'user', text, images, id: held.id },
      delivery(held.id, 'queued'),
    ]);
    if (isRunning && input.isLive) this.deliverLive(job, held);
    else if (isRunning) {
      this.host.runs.hold(job.id, held);
      if (when === 'interrupt') this.host.interrupt(job);
      else this.host.keepRunning(job);
    } else {
      this.host.runs.continueWith(job, [held], this.host.runs.takeParked(job.id));
    }
    return { id: held.id, state: 'queued', job: structuredClone(job) };
  }

  /** Claude Code reads stream-json as it works: written now, read at its next step. */
  private deliverLive(job: TeamJob, held: HeldMessage): void {
    const { runtime, runs } = this.host;
    runtime.schedule(SENT_MS, () => {
      if (isWorking(job.state)) runs.apply(job, [delivery(held.id, 'sent')]);
    });
    runtime.schedule(DELIVERED_MS, () => {
      // Stopped meanwhile: it goes with the next run.
      if (!isWorking(job.state)) {
        runs.hold(job.id, held);
        return;
      }
      runs.apply(job, [delivery(held.id, 'delivered')]);
      runtime.schedule(ACK_MS, () => {
        if (isWorking(job.state)) runs.apply(job, acknowledge(this.host.flavorOf(job), held.text));
      });
    });
  }
}
