import { createPinia } from 'pinia';
import '../../styles/base.css';
import { startWindow } from '../start-window';
import SettingsApp from './SettingsApp.vue';

startWindow('settings', SettingsApp, [createPinia()]);
