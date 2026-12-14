import '../../styles/base.css';
import { startWindow } from '../start-window';
import { guardWindow } from '../window-guards';
import ShelfApp from './ShelfApp.vue';

guardWindow(window);
startWindow('shelf', ShelfApp);
