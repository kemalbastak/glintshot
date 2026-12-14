export function twoAnimationFrames(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
  });
}

export function twoAnimationFramesWithin(limitMs: number): Promise<void> {
  return new Promise((resolve) => {
    const limit = setTimeout(resolve, limitMs);
    void twoAnimationFrames().then(() => {
      clearTimeout(limit);
      resolve();
    });
  });
}
