import type { ShelfCursor, ShelfPage, ShelfSection } from '../../ipc/types';

export type Ask = 'more' | 'refresh' | 'search';

export interface Scope {
  section: ShelfSection;
  text: string;
}

export interface QueryHost {
  ask(scope: Scope, after: ShelfCursor | null, limit: number): Promise<ShelfPage>;
  scope(): Scope;
  loadedCount(): number;
  take(page: ShelfPage, asked: Ask, scope: Scope): void;
  failed(error: unknown, asked: Ask | null): void;
}

const ASKS: readonly Ask[] = ['more', 'refresh', 'search'];
const PAGE = 50;
const MAX_PAGE = 100;

function stronger(one: Ask | null, other: Ask): Ask {
  return one !== null && ASKS.indexOf(one) > ASKS.indexOf(other) ? one : other;
}

export class ListQuery {
  private next: ShelfCursor | null = null;
  private waiting: Ask | null = null;
  private isRunning = false;
  private session = 0;

  constructor(private readonly host: QueryHost) {}

  get hasMore(): boolean {
    return this.next !== null;
  }

  restart(next: ShelfCursor | null): void {
    this.session += 1;
    this.waiting = null;
    this.next = next;
  }

  request(asked: Ask): void {
    this.waiting = stronger(this.waiting, asked);
    if (!this.isRunning) void this.drain();
  }

  private async drain(): Promise<void> {
    this.isRunning = true;
    while (this.waiting !== null) {
      const asked = this.waiting;
      this.waiting = null;
      if (asked !== 'more' || this.hasMore) await this.answer(asked);
    }
    this.isRunning = false;
  }

  private async answer(asked: Ask): Promise<void> {
    const { session } = this;
    const scope = this.host.scope();
    const isDropped = (): boolean =>
      session !== this.session || (this.waiting !== null && this.waiting !== 'more');
    try {
      const page = await this.pageFor(asked, scope, isDropped);
      if (!isDropped()) {
        this.next = page.next;
        this.host.take(page, asked, scope);
        return;
      }
    } catch (error) {
      this.host.failed(error, isDropped() ? null : asked);
      if (!isDropped()) return;
    }
    if (session === this.session && asked !== 'more') this.waiting = stronger(this.waiting, asked);
  }

  private async pageFor(asked: Ask, scope: Scope, isDropped: () => boolean): Promise<ShelfPage> {
    if (asked === 'more') return this.host.ask(scope, this.next, PAGE);
    if (asked === 'search') return this.host.ask(scope, null, PAGE);
    const count = Math.max(this.host.loadedCount(), PAGE);
    let page = await this.host.ask(scope, null, Math.min(count, MAX_PAGE));
    let items = page.items;
    while (page.next && items.length < count && !isDropped()) {
      page = await this.host.ask(scope, page.next, Math.min(count - items.length, MAX_PAGE));
      items = [...items, ...page.items];
    }
    return { ...page, items };
  }
}
