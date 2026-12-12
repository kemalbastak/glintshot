import { defineComponent, h, onMounted } from 'vue';
import { useI18n } from 'vue-i18n';
import '../../styles/base.css';
import { exportEditor, invokeCommand } from '../../ipc/commands';
import { reportError } from '../../ipc/errors';
import { startWindow } from '../start-window';
import { guardWindow } from '../window-guards';
import EditorApp from './EditorApp.vue';
import { EditorSession, connectEditorEvents, type EditorBridge } from './session';

const bridge: EditorBridge = {
  open: () => invokeCommand('editor_open', {}),
  async painted() {
    await invokeCommand('editor_painted', {});
  },
  async dirty(revision, dirty) {
    await invokeCommand('editor_dirty', { revision, dirty });
  },
  exportImage: exportEditor,
  async close() {
    await invokeCommand('editor_close', {});
  },
  pickImage: () => invokeCommand('insert_image_pick', {}),
  async rememberTool(toolState) {
    await invokeCommand('remember_tool_state', { toolState });
  },
  report: (error) => reportError('editor', error),
};

const EditorWindow = defineComponent(() => {
  const { t } = useI18n();
  const session = new EditorSession(document.createElement('div'), bridge, () => t('tool.text'));
  window.addEventListener('pagehide', () => session.dispose(), { once: true });
  onMounted(() =>
    connectEditorEvents(session).then(
      () => session.start(),
      (error: unknown) => session.fail(error),
    ),
  );
  return () => h(EditorApp, { session });
});

guardWindow(window);
startWindow('editor', EditorWindow);
