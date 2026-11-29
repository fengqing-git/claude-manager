import type { PhoneNotice } from '../types';

/** `MAX_PHONE_NOTICES` in cm-proto. */
const MAX_NOTICES = 8;

/** The notices the daemon keeps in memory: one per device, the newest first. */
export class MockPhoneNotices {
  private list: PhoneNotice[] = [];

  add(notice: PhoneNotice): void {
    const others = this.list.filter((known) => known.device !== notice.device);
    this.list = [notice, ...others].slice(0, MAX_NOTICES);
  }

  find(device: string): PhoneNotice | undefined {
    return this.list.find((notice) => notice.device === device);
  }

  remove(device: string): void {
    this.list = this.list.filter((notice) => notice.device !== device);
  }

  clear(): void {
    this.list = [];
  }

  /** As `RemoteStatus.notices` says them: with the phone's id while it is paired here. */
  view(phoneOf: (device: string) => string | undefined): PhoneNotice[] {
    return this.list.map(({ phone: _stale, ...notice }) => {
      const phone = phoneOf(notice.device);
      return phone ? { ...notice, phone } : notice;
    });
  }
}
