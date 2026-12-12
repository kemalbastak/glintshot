<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import Button from '../../components/Button.vue';
import Icon from '../../components/Icon.vue';
import { invokeCommand } from '../../ipc/commands';
import { reportError, toGlintError, type GlintError } from '../../ipc/errors';
import type { CommandResult, PermissionView } from '../../ipc/types';

const CHECK_INTERVAL_MS = 2_000;

const { t } = useI18n();
const permission = shallowRef<PermissionView | null>(null);
const error = shallowRef<GlintError | null>(null);
const granted = computed(() => permission.value?.screenRecording === 'granted');

let interval: number | null = null;
let checking = false;

type PlainCommand =
  | 'permission_status'
  | 'request_screen_recording'
  | 'open_screen_recording_settings'
  | 'onboarding_restart'
  | 'onboarding_close';

async function attempt<K extends PlainCommand>(name: K): Promise<CommandResult[K] | undefined> {
  try {
    const result = await invokeCommand(name, {});
    error.value = null;
    return result;
  } catch (e) {
    error.value = toGlintError(e);
    reportError('onboarding', error.value);
    return undefined;
  }
}

function stopChecking(): void {
  if (interval !== null) window.clearInterval(interval);
  interval = null;
}

async function adopt(next: PermissionView): Promise<void> {
  const wasMissing = permission.value?.screenRecording === 'notGranted';
  permission.value = next;
  if (next.screenRecording !== 'granted') return;
  stopChecking();
  if (wasMissing) await attempt('onboarding_close');
}

async function check(): Promise<void> {
  if (checking) return;
  checking = true;
  const current = await attempt('permission_status');
  checking = false;
  if (current) await adopt(current);
  else stopChecking();
}

async function request(): Promise<void> {
  const answer = await attempt('request_screen_recording');
  if (answer) await adopt(answer);
}

function startChecking(): void {
  stopChecking();
  interval = window.setInterval(() => void check(), CHECK_INTERVAL_MS);
  void check();
}

onMounted(() => {
  window.addEventListener('focus', startChecking);
  window.addEventListener('blur', stopChecking);
  if (document.hasFocus()) startChecking();
  else void check();
});

onBeforeUnmount(() => {
  window.removeEventListener('focus', startChecking);
  window.removeEventListener('blur', stopChecking);
  stopChecking();
});
</script>

<template>
  <main class="onboarding">
    <span class="onboarding__tile"><Icon name="logo" :size="32" /></span>
    <h1 class="onboarding__title">{{ t('onboarding.title') }}</h1>
    <p class="onboarding__body">{{ t('onboarding.body') }}</p>
    <ol class="onboarding__steps">
      <li>{{ t('onboarding.step1') }}</li>
      <li>{{ t('onboarding.step2') }}</li>
      <li>{{ t('onboarding.step3') }}</li>
    </ol>
    <p class="onboarding__status" :class="{ 'onboarding__status--granted': granted }" role="status">
      <template v-if="permission">
        <Icon :name="granted ? 'check' : 'warning'" :size="16" />
        {{ granted ? t('onboarding.statusGranted') : t('onboarding.statusNotGranted') }}
      </template>
    </p>
    <p v-if="error" class="onboarding__error" role="alert">
      {{ t(error.messageKey, { ...error.params }) }}
    </p>
    <div class="onboarding__actions">
      <Button v-if="!granted" variant="primary" @click="attempt('open_screen_recording_settings')">
        {{ t('onboarding.openSettings') }}
      </Button>
      <Button v-if="permission && !granted && !permission.requestedThisSession" @click="request">
        {{ t('onboarding.request') }}
      </Button>
      <Button class="onboarding__restart" @click="attempt('onboarding_restart')">
        {{ t('onboarding.restart') }}
      </Button>
      <Button v-if="granted" @click="attempt('onboarding_close')">{{ t('common.close') }}</Button>
    </div>
    <p class="onboarding__note">{{ t('onboarding.restartNote') }}</p>
  </main>
</template>

<style scoped>
.onboarding {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-block-size: 100vh;
  padding: 32px;
  background: var(--surface-panel);
  color: var(--text-primary);
}

.onboarding__tile {
  display: grid;
  place-items: center;
  inline-size: 56px;
  block-size: 56px;
  border-radius: var(--r-14);
  background: var(--surface-sunken);
  color: var(--color-accent);
}

.onboarding__title {
  margin: 0;
  font-size: 20px;
  font-weight: 700;
}

.onboarding__body {
  margin: 0;
  color: var(--text-secondary);
}

.onboarding__steps {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding-inline-start: 20px;
}

.onboarding__status {
  display: flex;
  align-items: center;
  gap: 8px;
  min-block-size: 20px;
  margin: 0;
  color: var(--warning-text);
  font-size: 13px;
}

.onboarding__status--granted {
  color: var(--success);
}

.onboarding__error {
  margin: 0;
  color: var(--danger-text);
  font-size: 13px;
}

.onboarding__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-block-start: auto;
}

.onboarding__actions .onboarding__restart:not(:hover) {
  border-color: transparent;
  background: transparent;
}

.onboarding__note {
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
}
</style>
