<script setup lang="ts">
import { computed, onMounted, shallowRef, useId, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import { reportError, toGlintError } from '../../../ipc/errors';
import { PAGE_SIZE, findByName, loadLicences, type LicenceEntry } from '../licences';

defineEmits<{ close: [] }>();

const { t } = useI18n();
const textId = useId();
const heading = useTemplateRef<HTMLElement>('heading');

const entries = shallowRef<LicenceEntry[]>([]);
const phase = shallowRef<'loading' | 'failed' | 'loaded'>('loading');
const query = shallowRef('');
const page = shallowRef(0);
const opened = shallowRef<LicenceEntry | null>(null);

const found = computed(() => findByName(entries.value, query.value));
const first = computed(() => page.value * PAGE_SIZE);
const shown = computed(() => found.value.slice(first.value, first.value + PAGE_SIZE));
const isLastPage = computed(() => first.value + PAGE_SIZE >= found.value.length);
const statusText = computed(() => {
  if (phase.value === 'loading') return t('about.components.loading');
  if (phase.value === 'failed') return '';
  if (found.value.length === 0) return t('about.components.none');
  return t('about.components.count', {
    from: first.value + 1,
    to: first.value + shown.value.length,
    total: found.value.length,
  });
});

async function load(): Promise<void> {
  phase.value = 'loading';
  try {
    entries.value = await loadLicences();
    phase.value = 'loaded';
  } catch (e) {
    reportError('settings', toGlintError(e));
    phase.value = 'failed';
  }
}

function show(next: number): void {
  page.value = next;
  opened.value = null;
}

function search(event: Event): void {
  query.value = (event.target as HTMLInputElement).value;
  show(0);
}

onMounted(() => {
  heading.value?.querySelector('button')?.focus();
  void load();
});
</script>

<template>
  <section class="components" :aria-label="t('about.components')">
    <div ref="heading" class="components__heading">
      <Button @click="$emit('close')">{{ t('about.components.back') }}</Button>
      <h2 class="components__title">{{ t('about.components') }}</h2>
    </div>

    <input
      v-if="phase === 'loaded'"
      class="components__search"
      type="search"
      tabindex="0"
      autocomplete="off"
      spellcheck="false"
      :aria-label="t('about.components.search')"
      :placeholder="t('about.components.search')"
      :value="query"
      @input="search"
    />

    <p class="components__status" role="status">{{ statusText }}</p>

    <div v-if="found.length > PAGE_SIZE" class="components__pages">
      <Button :disabled="page === 0" @click="show(page - 1)">
        {{ t('about.components.previous') }}
      </Button>
      <Button :disabled="isLastPage" @click="show(page + 1)">
        {{ t('about.components.next') }}
      </Button>
    </div>

    <template v-if="phase === 'failed'">
      <p class="components__error" role="alert">{{ t('about.components.failed') }}</p>
      <div>
        <Button @click="load">{{ t('common.retry') }}</Button>
      </div>
    </template>

    <ul v-if="shown.length > 0" class="components__list">
      <li
        v-for="entry in shown"
        :key="`${entry.name} ${entry.version}`"
        class="components__item"
        data-test="component"
      >
        <button
          type="button"
          tabindex="0"
          class="components__entry"
          :aria-expanded="opened === entry"
          :aria-controls="opened === entry ? textId : undefined"
          @click="opened = opened === entry ? null : entry"
        >
          <span class="components__name">{{ entry.name }}</span>
          <span class="components__detail">{{ entry.version }}</span>
          <span class="components__detail">{{ entry.license }}</span>
        </button>
        <div v-if="opened === entry" :id="textId">
          <p v-for="(text, index) in entry.texts" :key="index" class="components__text">
            {{ text }}
          </p>
        </div>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.components {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.components__heading {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px;
}

.components__title,
.components__status,
.components__error,
.components__text {
  margin: 0;
}

.components__title {
  font-size: 16px;
  font-weight: 600;
}

.components__search {
  min-block-size: var(--hit-36);
  padding-inline: 10px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-6);
  background: var(--surface-control);
  color: var(--text-primary);
  font-size: 13px;
}

.components__search::placeholder {
  color: var(--text-muted);
  opacity: 1;
}

.components__status {
  color: var(--text-muted);
  font-size: 12px;
}

.components__status:empty {
  display: none;
}

.components__error {
  color: var(--danger-text);
  font-size: 13px;
}

.components__list {
  margin: 0;
  padding: 0;
  list-style: none;
}

.components__item {
  border-block-end: 1px solid var(--border-subtle);
}

.components__entry {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  column-gap: 12px;
  inline-size: 100%;
  min-block-size: var(--hit-40);
  padding-block: 6px;
  padding-inline: 4px;
  border: 0;
  background: transparent;
  color: var(--text-primary);
  font-size: 13px;
  text-align: start;
  cursor: pointer;
}

.components__name {
  flex: 1;
  min-inline-size: 0;
  overflow-wrap: anywhere;
}

.components__detail {
  color: var(--text-muted);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.components__text {
  padding-block: 8px;
  padding-inline: 4px;
  color: var(--text-secondary);
  font-family: var(--font-mono);
  font-size: 12px;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.components__pages {
  display: flex;
  gap: 10px;
}
</style>
