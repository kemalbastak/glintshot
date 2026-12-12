import { ANNOTATION_FONT_FAMILY, MAX_TEXT_LENGTH, TEXT_LINE_HEIGHT } from './style';

export interface TextEditOptions {
  cssX: number;
  cssY: number;
  fontCssPx: number;
  color: string;
  onInput(hasText: boolean): void;
  onCommit(text: string): void;
  onCancel(): void;
}

interface OpenEditor {
  area: HTMLTextAreaElement;
  options: TextEditOptions;
  detach(): void;
}

export class TextEditorOverlay {
  private readonly host: HTMLElement;
  private editor: OpenEditor | null = null;
  private isComposing = false;

  constructor(host: HTMLElement) {
    this.host = host;
  }

  get isOpen(): boolean {
    return this.editor !== null;
  }

  get composing(): boolean {
    return this.isComposing;
  }

  open(o: TextEditOptions): HTMLTextAreaElement {
    this.close();
    const area = document.createElement('textarea');
    area.maxLength = MAX_TEXT_LENGTH;
    area.rows = 1;
    area.cols = 1;
    area.spellcheck = false;
    area.wrap = 'off';
    Object.assign(area.style, {
      position: 'absolute',
      left: `${o.cssX}px`,
      top: `${o.cssY}px`,
      margin: '0',
      padding: '0',
      border: '0',
      background: 'transparent',
      color: o.color,
      caretColor: o.color,
      fontFamily: ANNOTATION_FONT_FAMILY,
      fontSize: `${o.fontCssPx}px`,
      fontWeight: '700',
      lineHeight: String(TEXT_LINE_HEIGHT),
      resize: 'none',
      overflow: 'hidden',
      whiteSpace: 'pre',
    });
    const onCompositionStart = (): void => {
      this.isComposing = true;
    };
    const onCompositionEnd = (): void => {
      this.isComposing = false;
    };
    const onInput = (): void => {
      const lines = area.value.split('\n');
      area.rows = Math.max(1, lines.length);
      area.cols = Math.max(1, ...lines.map((line) => Array.from(line).length + 1));
      o.onInput(area.value !== '');
    };
    const onKeyDown = (e: KeyboardEvent): void => {
      e.stopPropagation();
      if (this.isComposing || e.isComposing) return;
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        this.commit();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        this.cancel();
      }
    };
    area.addEventListener('compositionstart', onCompositionStart);
    area.addEventListener('compositionend', onCompositionEnd);
    area.addEventListener('input', onInput);
    area.addEventListener('keydown', onKeyDown);
    this.editor = {
      area,
      options: o,
      detach: () => {
        area.removeEventListener('compositionstart', onCompositionStart);
        area.removeEventListener('compositionend', onCompositionEnd);
        area.removeEventListener('input', onInput);
        area.removeEventListener('keydown', onKeyDown);
        area.remove();
      },
    };
    this.host.appendChild(area);
    area.focus();
    return area;
  }

  commit(): void {
    const editor = this.editor;
    if (!editor) return;
    const text = editor.area.value;
    this.close();
    editor.options.onCommit(text);
  }

  close(): void {
    this.editor?.detach();
    this.editor = null;
    this.isComposing = false;
  }

  private cancel(): void {
    const editor = this.editor;
    if (!editor) return;
    this.close();
    editor.options.onCancel();
  }
}
