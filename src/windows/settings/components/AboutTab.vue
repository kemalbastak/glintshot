<script setup lang="ts">
import { nextTick, onMounted, shallowRef, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../../components/Button.vue';
import Icon from '../../../components/Icon.vue';
import { invokeCommand } from '../../../ipc/commands';
import { shownError } from '../../../ipc/errors';
import type {
  AppInfoView,
  CommandErrorView,
  ErrorCode,
  LinkId,
  SettingsView,
} from '../../../ipc/types';
import { useEvent } from '../../../ipc/use-event';
import { useUpdaterStore } from '../../../stores/updater';
import { useShortcutText } from '../shortcut-text';
import LicenceList from './LicenceList.vue';
import UpdateBlock from './UpdateBlock.vue';

defineProps<{ view: SettingsView }>();

const LINK_OUTCOMES: ReadonlySet<ErrorCode> = new Set(['not-found', 'unsupported']);
const NO_OUTCOMES: ReadonlySet<ErrorCode> = new Set();

const { t } = useI18n();
const { commandErrorText } = useShortcutText();
const updater = useUpdaterStore();
const componentsButton = useTemplateRef<HTMLElement>('componentsButton');

const info = shallowRef<AppInfoView | null>(null);
const error = shallowRef<CommandErrorView | null>(null);
const areComponentsShown = shallowRef(false);

async function load(): Promise<void> {
  try {
    info.value = await invokeCommand('app_info', {});
  } catch (e) {
    error.value = shownError('settings', e, NO_OUTCOMES);
  }
}

async function openLink(id: LinkId): Promise<void> {
  error.value = null;
  try {
    await invokeCommand('open_link', { id });
  } catch (e) {
    error.value = shownError('settings', e, LINK_OUTCOMES);
  }
}

async function closeComponents(): Promise<void> {
  areComponentsShown.value = false;
  await nextTick();
  componentsButton.value?.querySelector('button')?.focus();
}

useEvent('settings', 'settings:show-tab', ({ tab }) => {
  if (tab === 'about') areComponentsShown.value = false;
});
void useEvent('settings', 'updater:changed', updater.follow).then(updater.load);

onMounted(load);
</script>

<template>
  <LicenceList v-if="areComponentsShown" @close="closeComponents" />
  <div v-else id="about" class="about">
    <div class="about__app">
      <div class="about__logo" role="img" :aria-label="t('about.logo')">
        <Icon name="logo" :size="52" />
      </div>
      <h2 class="about__name">Glintshot</h2>
      <p v-if="info" class="about__version">{{ t('about.version', { version: info.version }) }}</p>
      <p class="about__tagline">{{ t('about.tagline') }}</p>
    </div>

    <section class="about__updates" :aria-label="t('about.updates')">
      <UpdateBlock
        :switches="view.settings.updates"
        :links="info?.links ?? false"
        @open-release="openLink('release')"
      />
      <div class="about__privacy" data-test="privacy">
        <p>{{ t('about.privacy') }}</p>
        <p v-if="updater.view && updater.view.state !== 'unconfigured'">
          {{ t('about.privacy.updates') }}
        </p>
      </div>
    </section>

    <p v-if="error" class="about__error" role="alert">{{ commandErrorText(error) }}</p>

    <div v-if="info?.links" class="about__links" role="group" :aria-label="t('about.links')">
      <Button @click="openLink('source')">{{ t('about.links.source') }}</Button>
      <Button @click="openLink('issues')">{{ t('about.links.issues') }}</Button>
      <Button @click="openLink('translate')">{{ t('about.links.translate') }}</Button>
    </div>

    <div ref="componentsButton" class="about__licence">
      <p v-if="info?.license" class="about__version">
        {{ t('about.licence', { license: info.license }) }}
      </p>
      <Button @click="areComponentsShown = true">{{ t('about.components') }}</Button>
    </div>
  </div>
</template>

<style scoped>
.about {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 28px;
  padding-block-start: 20px;
}

.about__app {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  max-inline-size: 420px;
  text-align: center;
}

.about__logo {
  display: flex;
  align-items: center;
  justify-content: center;
  inline-size: 88px;
  block-size: 88px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-22);
  background: var(--surface-sunken);
  color: var(--color-accent);
}

.about__name,
.about__version,
.about__tagline,
.about__error,
.about__privacy p {
  margin: 0;
}

.about__name {
  font-size: 28px;
  font-weight: 700;
}

.about__version {
  color: var(--text-muted);
  font-size: 13px;
}

.about__tagline {
  color: var(--text-secondary-alt);
  font-size: 14px;
}

.about__updates {
  display: flex;
  flex-direction: column;
  gap: 14px;
  inline-size: 100%;
  max-inline-size: 480px;
}

.about__privacy {
  display: flex;
  flex-direction: column;
  gap: 6px;
  color: var(--text-secondary);
  font-size: 13px;
}

.about__error {
  color: var(--danger-text);
  font-size: 13px;
}

.about__links,
.about__licence {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: center;
  gap: 10px;
}
</style>
