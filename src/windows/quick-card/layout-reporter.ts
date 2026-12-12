export interface LayoutSize {
  width: number;
  height: number;
}

type Pending = 'present' | 'resize' | null;

const MAX_EXTENT = 800;
const HIDDEN_WINDOW_FRAME_MS = 100;

const commandExtent = (px: number): number => Math.min(MAX_EXTENT, Math.max(1, Math.ceil(px)));

export class LayoutReporter {
  private pending: Pending = null;
  private sent: LayoutSize | null = null;
  private frame: { animation: number; fallback: number } | null = null;

  constructor(
    private readonly measure: () => LayoutSize,
    private readonly send: (size: LayoutSize) => void,
  ) {}

  present(): void {
    this.pending = 'present';
    this.flush();
  }

  resize(): void {
    this.pending ??= 'resize';
    this.flush();
  }

  cancel(): void {
    this.pending = null;
  }

  dispose(): void {
    this.cancel();
    this.endFrame();
  }

  private flush(): void {
    if (this.frame || !this.pending) return;
    const { width, height } = this.measure();
    const size = { width: commandExtent(width), height: commandExtent(height) };
    const unchanged = this.sent?.width === size.width && this.sent.height === size.height;
    const redundant = this.pending === 'resize' && unchanged;
    this.pending = null;
    if (redundant) return;
    this.sent = size;
    this.startFrame();
    this.send(size);
  }

  private startFrame(): void {
    const next = (): void => {
      this.endFrame();
      this.flush();
    };
    this.frame = {
      animation: requestAnimationFrame(next),
      fallback: window.setTimeout(next, HIDDEN_WINDOW_FRAME_MS),
    };
  }

  private endFrame(): void {
    if (!this.frame) return;
    cancelAnimationFrame(this.frame.animation);
    window.clearTimeout(this.frame.fallback);
    this.frame = null;
  }
}
