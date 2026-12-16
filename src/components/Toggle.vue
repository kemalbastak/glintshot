<script setup lang="ts">
withDefaults(defineProps<{ label: string; disabled?: boolean; describedBy?: string }>(), {
  disabled: false,
  describedBy: undefined,
});

const checked = defineModel<boolean>({ required: true });
</script>

<template>
  <label class="toggle" :class="{ 'toggle--disabled': disabled }">
    <input
      v-model="checked"
      type="checkbox"
      tabindex="0"
      class="toggle__box"
      :disabled="disabled"
      :aria-describedby="describedBy"
    />
    <span class="toggle__label">{{ label }}</span>
  </label>
</template>

<style scoped>
.toggle {
  display: flex;
  align-items: center;
  gap: 10px;
  min-block-size: var(--hit-36);
  color: var(--text-primary);
  font-size: 13px;
  cursor: pointer;
}

.toggle__box {
  flex: none;
  inline-size: 18px;
  block-size: 18px;
  margin: 0;
  accent-color: var(--color-accent);
  cursor: inherit;
}

.toggle--disabled {
  color: var(--text-disabled);
  cursor: default;
}
</style>
