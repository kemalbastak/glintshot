<script setup lang="ts">
import { computed, shallowRef, useId, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { isHexColor } from '../../../annotation';
import RangeSlider from '../../../components/RangeSlider.vue';
import Segmented from '../../../components/Segmented.vue';
import Select from '../../../components/Select.vue';
import SwatchRow from '../../../components/SwatchRow.vue';
import Toggle from '../../../components/Toggle.vue';
import type { FontSizePt, SettingsView } from '../../../ipc/types';
import { useSettingsStore } from '../../../stores/settings';
import SettingsRow from './SettingsRow.vue';
import SettingsSection from './SettingsSection.vue';

const props = defineProps<{ view: SettingsView }>();

const FONT_SIZES: readonly FontSizePt[] = [14, 18, 24, 32];

const { t } = useI18n();
const store = useSettingsStore();
const hexErrorId = useId();
const arrowHintId = useId();
const mosaicHintId = useId();

const editor = computed(() => props.view.settings.editor);

const hexDraft = shallowRef(editor.value.defaultColor);
const hexInvalid = shallowRef(false);

watch(
  () => editor.value.defaultColor,
  (color) => {
    hexDraft.value = color;
    hexInvalid.value = false;
  },
);

const strokes = computed(() => [
  { value: 'thin' as const, label: t('stroke.thin') },
  { value: 'medium' as const, label: t('stroke.medium') },
  { value: 'thick' as const, label: t('stroke.thick') },
]);

const fontSizes = computed(() =>
  [...new Set([...FONT_SIZES, editor.value.fontSizePt])]
    .sort((a, b) => a - b)
    .map((size) => ({ value: String(size), label: t('settings.editor.points', { n: size }) })),
);

const arrows = computed(() => [
  { value: 'straight' as const, label: t('settings.editor.arrow.straight') },
  { value: 'curved' as const, label: t('settings.editor.arrow.curved'), disabled: true },
  { value: 'double' as const, label: t('settings.editor.arrow.double'), disabled: true },
]);

const mosaics = computed(() => [
  { value: 'pixelate' as const, label: t('settings.editor.mosaic.pixelate') },
  { value: 'blur' as const, label: t('settings.editor.mosaic.blur'), disabled: true },
  { value: 'solid' as const, label: t('settings.editor.mosaic.solid'), disabled: true },
]);

const sameColor = (a: string, b: string): boolean =>
  parseInt(a.slice(1), 16) === parseInt(b.slice(1), 16);

function setColor(hex: string): void {
  hexInvalid.value = !isHexColor(hex);
  if (hexInvalid.value || sameColor(hex, editor.value.defaultColor)) return;
  void store.apply({ op: 'setDefaultColor', value: hex });
}

function setFontSize(value: string): void {
  const size = FONT_SIZES.find((known) => String(known) === value);
  if (size !== undefined) void store.apply({ op: 'setFontSize', value: size });
}
</script>

<template>
  <div class="editor-tab">
    <SettingsSection :title="t('settings.editor.style')">
      <SettingsRow
        :label="t('settings.editor.color')"
        :error="hexInvalid ? t('popover.hexInvalid') : undefined"
        :error-id="hexErrorId"
      >
        <span class="editor-tab__colors">
          <SwatchRow :color="editor.defaultColor" @color="setColor" />
          <input
            v-model="hexDraft"
            class="editor-tab__hex"
            type="text"
            tabindex="0"
            maxlength="7"
            autocomplete="off"
            spellcheck="false"
            :aria-label="t('popover.customHex')"
            :aria-invalid="hexInvalid"
            :aria-describedby="hexInvalid ? hexErrorId : undefined"
            @change="setColor(hexDraft)"
          />
        </span>
      </SettingsRow>
      <SettingsRow :label="t('settings.editor.stroke')">
        <Segmented
          :label="t('settings.editor.stroke')"
          :options="strokes"
          :model-value="editor.strokeWidth"
          @update:model-value="store.apply({ op: 'setStrokeWidth', value: $event })"
        />
      </SettingsRow>
      <SettingsRow :label="t('settings.editor.fontSize')">
        <Select
          :label="t('settings.editor.fontSize')"
          :options="fontSizes"
          :model-value="String(editor.fontSizePt)"
          @update:model-value="setFontSize"
        />
      </SettingsRow>
      <SettingsRow
        :label="t('settings.editor.arrow')"
        :help="t('settings.editor.availableV03')"
        :help-id="arrowHintId"
      >
        <Segmented
          :label="t('settings.editor.arrow')"
          :options="arrows"
          :hint-id="arrowHintId"
          :model-value="editor.arrowStyle"
          @update:model-value="store.apply({ op: 'setArrowStyle', value: $event })"
        />
      </SettingsRow>
    </SettingsSection>

    <SettingsSection :title="t('settings.editor.redaction')">
      <SettingsRow
        :label="t('settings.editor.mosaic')"
        :help="t('settings.editor.availableV03')"
        :help-id="mosaicHintId"
      >
        <Segmented
          :label="t('settings.editor.mosaic')"
          :options="mosaics"
          :hint-id="mosaicHintId"
          :model-value="editor.mosaic.mode"
          @update:model-value="store.apply({ op: 'setMosaicMode', value: $event })"
        />
      </SettingsRow>
      <SettingsRow :label="t('settings.editor.intensity')">
        <RangeSlider
          :label="t('settings.editor.intensity')"
          :min="1"
          :max="10"
          :value="editor.mosaic.intensity"
          @change="store.apply({ op: 'setMosaicIntensity', value: $event })"
        />
      </SettingsRow>
    </SettingsSection>

    <SettingsSection :title="t('settings.editor.behavior')">
      <SettingsRow>
        <Toggle
          class="editor-tab__toggle"
          :label="t('settings.editor.rememberTool')"
          :model-value="editor.rememberLastTool"
          @update:model-value="store.apply({ op: 'setRememberLastTool', value: $event })"
        />
      </SettingsRow>
      <SettingsRow>
        <Toggle
          class="editor-tab__toggle"
          :label="t('settings.editor.closeAfterSave')"
          :model-value="editor.closeAfterSave"
          @update:model-value="store.apply({ op: 'setCloseAfterSave', value: $event })"
        />
      </SettingsRow>
      <SettingsRow>
        <Toggle
          class="editor-tab__toggle"
          :label="t('settings.editor.retina2x')"
          :model-value="editor.saveRetina2x"
          @update:model-value="store.apply({ op: 'setSaveRetina2x', value: $event })"
        />
      </SettingsRow>
    </SettingsSection>
  </div>
</template>

<style scoped>
.editor-tab {
  display: flex;
  flex-direction: column;
  gap: 24px;
}

.editor-tab__colors {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
}

.editor-tab__hex {
  inline-size: 92px;
  min-block-size: var(--hit-36);
  padding-inline: 10px;
  border: 1px solid var(--border-strong);
  border-radius: var(--r-6);
  background: var(--surface-control);
  color: var(--text-primary);
  font-family: var(--font-mono);
  font-size: 12px;
}

.editor-tab__hex[aria-invalid='true'] {
  border-color: var(--danger-text);
}

.row .editor-tab__toggle {
  flex: 1;
  flex-direction: row-reverse;
  justify-content: space-between;
  min-inline-size: 0;
  font-size: 14px;
}
</style>
