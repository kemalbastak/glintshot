interface ClientPoint {
  readonly clientX: number;
  readonly clientY: number;
}

interface GestureLike extends Event, ClientPoint {
  readonly scale: number;
}

export class Pinch {
  private reached: number | null = null;

  constructor(private readonly onPinch: (factor: number, at: ClientPoint) => void) {}

  get active(): boolean {
    return this.reached !== null;
  }

  listen(target: EventTarget): void {
    target.addEventListener('gesturestart', (event) => {
      event.preventDefault();
      this.reached = 1;
    });
    target.addEventListener('gesturechange', (event) => {
      event.preventDefault();
      const gesture = event as GestureLike;
      if (this.reached === null || !(gesture.scale > 0)) return;
      this.onPinch(gesture.scale / this.reached, gesture);
      this.reached = gesture.scale;
    });
    target.addEventListener('gestureend', (event) => {
      event.preventDefault();
      this.reached = null;
    });
  }
}
