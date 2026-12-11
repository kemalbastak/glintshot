<script setup lang="ts">
defineProps<{ markup: string }>();
</script>

<template>
  <div v-html="markup" />
</template>
