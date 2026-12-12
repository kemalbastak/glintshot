export class PausableTimer {
  private handle: number | null = null;
  private startedAt = 0;

  constructor(
    private remainingMs: number,
    private readonly onElapsed: () => void,
  ) {
    this.resume();
  }

  pause(): void {
    if (this.handle === null) return;
    window.clearTimeout(this.handle);
    this.handle = null;
    this.remainingMs -= performance.now() - this.startedAt;
  }

  resume(): void {
    if (this.handle !== null) return;
    this.startedAt = performance.now();
    this.handle = window.setTimeout(this.onElapsed, this.remainingMs);
  }
}
