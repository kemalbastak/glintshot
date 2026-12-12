import '../../styles/base.css';
import { startWindow } from '../start-window';
import { guardWindow } from '../window-guards';
import PinApp from './PinApp.vue';

guardWindow(window);
startWindow('pin', PinApp);
