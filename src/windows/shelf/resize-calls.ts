import type { ShelfFrameView } from '../../ipc/types';

export interface ResizeHost {
  send(size: number, commit: boolean): Promise<ShelfFrameView>;
  done(frame: ShelfFrameView | null): void;
  failed(error: unknown): void;
}

export class ResizeCalls {
  private waiting: { size: number; commit: boolean } | null = null;
  private isSending = false;
  private frame = 0;
  private session = 0;

  constructor(private readonly host: ResizeHost) {}

  get isBusy(): boolean {
    return this.isSending || this.waiting !== null;
  }

  resize(size: number): void {
    this.waiting = { size, commit: false };
    this.plan();
  }

  commit(size: number): void {
    this.waiting = { size, commit: true };
    this.plan();
  }

  stop(): void {
    this.session += 1;
    this.waiting = null;
    this.unplan();
  }

  private plan(): void {
    if (this.isSending) return;
    if (this.waiting?.commit) {
      this.unplan();
      void this.send();
    } else if (this.waiting && this.frame === 0) {
      this.frame = requestAnimationFrame(() => {
        this.frame = 0;
        void this.send();
      });
    }
  }

  private unplan(): void {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
  }

  private async send(): Promise<void> {
    const next = this.waiting;
    if (next === null) return;
    const { session } = this;
    this.waiting = null;
    this.isSending = true;
    let frame: ShelfFrameView | null = null;
    try {
      frame = await this.host.send(next.size, next.commit);
    } catch (error) {
      this.host.failed(error);
    }
    this.isSending = false;
    if (session === this.session) this.host.done(frame);
    this.plan();
  }
}
