import { nextTick } from 'vue';

export type Motion = 'away' | 'in' | 'out';

export async function motionEnd(node: Element | null): Promise<void> {
  await nextTick();
  const motions = node?.getAnimations() ?? [];
  await Promise.allSettled(motions.map(({ finished }) => finished));
}
