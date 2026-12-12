<script setup lang="ts">
import { useId } from 'vue';

defineProps<{ title: string }>();

const headingId = useId();
</script>

<template>
  <section class="section" :aria-labelledby="headingId">
    <h2 :id="headingId" class="section__title">{{ title }}</h2>
    <slot />
  </section>
</template>

<style scoped>
.section {
  display: flex;
  flex-direction: column;
}

.section__title {
  margin-block: 0 6px;
  margin-inline: 0;
  color: var(--text-muted);
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.05em;
  text-transform: uppercase;
}
</style>
