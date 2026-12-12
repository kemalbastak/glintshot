import { describe, expect, it, vi } from 'vitest';
import { DirtyReporter, type DirtyState } from '../../../src/windows/editor/dirty-reporter';

interface Call {
  state: DirtyState;
  answer(): void;
  fail(error: Error): void;
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

function reporter() {
  const calls: Call[] = [];
  const onFailure = vi.fn<(error: unknown) => void>();
  const made = new DirtyReporter(
    (state) =>
      new Promise<void>((resolve, reject) => calls.push({ state, answer: resolve, fail: reject })),
    onFailure,
  );
  const sent = () => calls.map(({ state }) => [state.revision, state.dirty]);
  const last = () => calls.at(-1) as Call;
  return { made, calls, sent, last, onFailure };
}

describe('dirty reporter', () => {
  it('has one call in flight and sends only the latest state after it', async () => {
    const { made, sent, last } = reporter();
    made.report({ revision: 1, dirty: true });
    made.report({ revision: 2, dirty: false });
    made.report({ revision: 3, dirty: true });
    await flush();
    expect(sent()).toEqual([[1, true]]);
    expect(made.idle).toBe(false);
    last().answer();
    await flush();
    expect(sent()).toEqual([
      [1, true],
      [3, true],
    ]);
    last().answer();
    await flush();
    expect(sent()).toHaveLength(2);
    expect(made.idle).toBe(true);
  });

  it('settles only after every waiting state was answered', async () => {
    const { made, last } = reporter();
    const settled = vi.fn();
    expect(await made.settled()).toBe(true);
    made.report({ revision: 1, dirty: true });
    made.report({ revision: 2, dirty: true });
    void made.settled().then(settled);
    last().answer();
    await flush();
    expect(settled).not.toHaveBeenCalled();
    last().answer();
    await flush();
    expect(settled).toHaveBeenCalledExactlyOnceWith(true);
  });

  it('repeats a failed report once at once and then reports the failure', async () => {
    const { made, sent, last, onFailure } = reporter();
    const failure = new Error('refused');
    made.report({ revision: 1, dirty: true });
    last().fail(new Error('first'));
    await flush();
    expect(sent()).toEqual([
      [1, true],
      [1, true],
    ]);
    expect(onFailure).not.toHaveBeenCalled();
    last().fail(failure);
    await flush();
    expect(sent()).toHaveLength(2);
    expect(onFailure).toHaveBeenCalledExactlyOnceWith(failure);
    made.report({ revision: 2, dirty: false });
    expect(sent().at(-1)).toEqual([2, false]);
  });

  it('sends a newer state instead of repeating the failed one', async () => {
    const { made, sent, last, onFailure } = reporter();
    made.report({ revision: 1, dirty: true });
    made.report({ revision: 2, dirty: true });
    last().fail(new Error('first'));
    await flush();
    expect(sent()).toEqual([
      [1, true],
      [2, true],
    ]);
    last().answer();
    await flush();
    expect(onFailure).not.toHaveBeenCalled();
  });

  it('tries a state that never arrived again when someone waits for it', async () => {
    const { made, sent, last } = reporter();
    made.report({ revision: 1, dirty: true });
    last().fail(new Error('first'));
    await flush();
    last().fail(new Error('second'));
    await flush();
    const arrived = made.settled();
    await flush();
    expect(sent()).toHaveLength(3);
    last().answer();
    expect(await arrived).toBe(true);
    expect(await made.settled()).toBe(true);
    expect(sent()).toHaveLength(3);
  });

  it('says so when the state still does not arrive', async () => {
    const { made, last } = reporter();
    made.report({ revision: 1, dirty: true });
    const arrived = made.settled();
    last().fail(new Error('first'));
    await flush();
    last().fail(new Error('second'));
    expect(await arrived).toBe(false);
  });
});
