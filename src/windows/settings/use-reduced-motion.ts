import { onBeforeUnmount, onMounted, readonly, shallowRef, type Ref } from 'vue';

export function useReducedMotion(): Readonly<Ref<boolean>> {
  const motion = matchMedia('(prefers-reduced-motion: reduce)');
  const isReduced = shallowRef(motion.matches);
  const follow = (): void => {
    isReduced.value = motion.matches;
  };

  onMounted(() => motion.addEventListener('change', follow));
  onBeforeUnmount(() => motion.removeEventListener('change', follow));
  return readonly(isReduced);
}
