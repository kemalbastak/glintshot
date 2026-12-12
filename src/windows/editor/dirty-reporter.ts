export interface DirtyState {
  readonly revision: number;
  readonly dirty: boolean;
}

export class DirtyReporter {
  private readonly send: (state: DirtyState) => Promise<void>;
  private readonly onFailure: (error: unknown) => void;
  private waiting: DirtyState | null = null;
  private lost: DirtyState | null = null;
  private delivery: Promise<boolean> | null = null;

  constructor(send: (state: DirtyState) => Promise<void>, onFailure: (error: unknown) => void) {
    this.send = send;
    this.onFailure = onFailure;
  }

  get idle(): boolean {
    return this.delivery === null;
  }

  report(state: DirtyState): void {
    this.waiting = state;
    this.delivery ??= this.deliver();
  }

  async settled(): Promise<boolean> {
    if (this.idle && this.lost) this.report(this.lost);
    let arrived = true;
    while (this.delivery) arrived = await this.delivery;
    return arrived;
  }

  private async deliver(): Promise<boolean> {
    let arrived = true;
    while (this.waiting) {
      const state = this.waiting;
      this.waiting = null;
      arrived = await this.arrives(state);
    }
    this.delivery = null;
    return arrived;
  }

  private async arrives(state: DirtyState): Promise<boolean> {
    try {
      await this.sendOrRepeat(state);
      this.lost = null;
      return true;
    } catch (error) {
      this.lost = state;
      this.onFailure(error);
      return false;
    }
  }

  private async sendOrRepeat(state: DirtyState): Promise<void> {
    try {
      await this.send(state);
    } catch {
      if (!this.waiting) await this.send(state);
    }
  }
}
