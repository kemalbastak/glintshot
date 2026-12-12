import { isTextField, pressesLetter } from '../../annotation-ui/keys';

function keepPage(event: Event): void {
  event.preventDefault();
}

function keepOwnMenu(event: Event): void {
  if (!isTextField(event.target)) event.preventDefault();
}

function isReload(event: KeyboardEvent): boolean {
  return event.key === 'F5' || ((event.metaKey || event.ctrlKey) && pressesLetter(event, 'R'));
}

function keepLoaded(event: KeyboardEvent): void {
  if (isReload(event)) event.preventDefault();
}

export function guardWindow(target: Window): () => void {
  target.addEventListener('dragover', keepPage);
  target.addEventListener('drop', keepPage);
  target.addEventListener('contextmenu', keepOwnMenu);
  target.addEventListener('keydown', keepLoaded, true);
  return () => {
    target.removeEventListener('dragover', keepPage);
    target.removeEventListener('drop', keepPage);
    target.removeEventListener('contextmenu', keepOwnMenu);
    target.removeEventListener('keydown', keepLoaded, true);
  };
}
