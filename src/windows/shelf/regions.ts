const CONTROL = 'input, button, [tabindex="0"]';

function controlOf(region: HTMLElement): HTMLElement[] {
  const control = region.matches(CONTROL) ? region : region.querySelector<HTMLElement>(CONTROL);
  return control ? [control] : [];
}

export function turnRegion(root: Element, by: 1 | -1): void {
  const regions = [...root.querySelectorAll<HTMLElement>('[data-region]:not([inert])')];
  const controls = regions.flatMap(controlOf);
  const at = controls.findIndex((control) =>
    control.closest('[data-region]')?.contains(document.activeElement),
  );
  const from = at < 0 && by < 0 ? 0 : at;
  controls.at((from + by) % controls.length)?.focus();
}
