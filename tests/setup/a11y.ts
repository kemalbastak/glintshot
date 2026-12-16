const NAMED_CONTROLS = [
  'button',
  'a[href]',
  'select',
  'textarea',
  'input:not([type="hidden"])',
  '[role="button"]',
  '[role="toolbar"]',
  '[role="checkbox"]',
  '[role="switch"]',
  '[role="tab"]',
  '[role^="menuitem"]',
  '[role="menu"]',
  '[role="tablist"]',
  '[role="listbox"]',
  '[role="option"]',
  '[role="group"]',
  '[role="region"]',
  '[role="dialog"]',
  '[role="alertdialog"]',
  '[role="separator"][tabindex]',
].join(', ');

const LABELABLE = new Set(['INPUT', 'SELECT', 'TEXTAREA']);
const NAMED_BY_AUTHOR = new Set([
  'toolbar',
  'menu',
  'tablist',
  'listbox',
  'group',
  'region',
  'dialog',
  'alertdialog',
]);

function visibleText(node: Node): string {
  if (node.nodeType === Node.TEXT_NODE) return node.textContent ?? '';
  if (!(node instanceof Element) || node.getAttribute('aria-hidden') === 'true') return '';
  return [...node.childNodes].map(visibleText).join('');
}

function labelledByText(element: Element): string {
  const ids = (element.getAttribute('aria-labelledby') ?? '').split(/\s+/).filter(Boolean);
  return ids.map((id) => element.ownerDocument.getElementById(id)?.textContent ?? '').join(' ');
}

function labelText(element: Element): string {
  if (!LABELABLE.has(element.tagName)) return '';
  const wrapping = element.closest('label');
  const explicit = element.id
    ? [...element.ownerDocument.querySelectorAll('label')].filter(
        (label) => label.htmlFor === element.id,
      )
    : [];
  return [wrapping, ...explicit].map((label) => (label ? visibleText(label) : '')).join(' ');
}

export function accessibleName(element: Element): string {
  const candidates = [
    labelledByText(element),
    element.getAttribute('aria-label') ?? '',
    labelText(element),
    LABELABLE.has(element.tagName) || NAMED_BY_AUTHOR.has(element.getAttribute('role') ?? '')
      ? ''
      : visibleText(element),
    element.getAttribute('title') ?? '',
  ];
  return candidates.map((text) => text.trim()).find((text) => text.length > 0) ?? '';
}

export function missingAccessibleNames(root: Element): string[] {
  const controls = [
    ...(root.matches(NAMED_CONTROLS) ? [root] : []),
    ...root.querySelectorAll(NAMED_CONTROLS),
  ];
  return controls
    .filter((control) => accessibleName(control) === '')
    .map((control) => control.outerHTML.slice(0, 120));
}

const LIVE = '[role="status"], [role="alert"], [aria-live], output';

function spokenNode(region: Element, node: Node): string {
  const isWhole =
    region.matches('[role="alert"]') || region.getAttribute('aria-atomic') !== 'false';
  return (isWhole ? visibleText(region) : visibleText(node)).replace(/^\s*·\s*/, '').trim();
}

export async function spokenDuring(act: () => Promise<unknown>): Promise<string[]> {
  const spoken: string[] = [];
  const hear = (records: MutationRecord[]): void => {
    const batch = new Map<Node, string>();
    for (const { type, target, addedNodes } of records) {
      for (const node of type === 'characterData' ? [target] : addedNodes) {
        const around = node instanceof Element ? node : node.parentElement;
        const region = around?.closest(LIVE);
        if (region) {
          if (region.closest('[aria-hidden="true"]')) continue;
          const isPart = region.getAttribute('aria-atomic') === 'false';
          batch.set(isPart ? node : region, spokenNode(region, node));
        } else if (node instanceof Element) {
          for (const alert of node.querySelectorAll('[role="alert"]')) {
            batch.set(alert, visibleText(alert).trim());
          }
        }
      }
    }
    spoken.push(...[...batch.values()].filter(Boolean));
  };
  const observer = new MutationObserver(hear);
  observer.observe(document.body, { subtree: true, childList: true, characterData: true });
  await act();
  hear(observer.takeRecords());
  observer.disconnect();
  return spoken;
}
