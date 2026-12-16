import { ANNOTATION_FONT_FAMILY, PALETTE, STROKE_PT, sameContent } from '../../annotation';
import type {
  AnnotationDoc,
  ArrowStyle,
  EngineSnapshot,
  Platform,
  Pt,
  ToolId,
  ViewSize,
} from '../../annotation';
import { loadFrame } from '../../annotation-ui/frame-loader';
import {
  applyToolDefaults,
  rememberable,
  restyleSelectedArrow,
  sameSnapshot,
  sameToolState,
  StrokeDrag,
} from '../../annotation-ui/host';
import { imageInvalid, insertImage, insertProblem } from '../../annotation-ui/insert-image';
import { activatesButton, isTextField } from '../../annotation-ui/keys';
import type { WheelLike } from '../../annotation-ui/wheel';
import { internalError, toGlintError, type GlintError } from '../../ipc/errors';
import { onEvent } from '../../ipc/events';
import { shotPixelsUrl } from '../../ipc/frame-url';
import type {
  EditorExportAction,
  EditorExportMetaView,
  EditorExportView,
  EditorSaveRequestedEvent,
  EditorSavedEvent,
  EditorView,
  LastToolId,
  ToolDefaultsView,
  ToolStateView,
} from '../../ipc/types';
import { twoAnimationFrames } from '../animation-frames';
import { DirtyReporter } from './dirty-reporter';
import { editorKey, type EditorKey } from './keyboard';
import { EditorWorkspace, type CanvasPointer, type CanvasSize, type ShownCrop } from './workspace';

export type { CanvasPointer, CanvasSize, ShownCrop } from './workspace';

export interface EditorBridge {
  open(): Promise<EditorView>;
  painted(): Promise<void>;
  dirty(revision: number, dirty: boolean): Promise<void>;
  exportImage(
    meta: EditorExportMetaView,
    rgba: Uint8Array,
    exportMs: number,
  ): Promise<EditorExportView>;
  close(): Promise<void>;
  pickImage(): Promise<ArrayBuffer>;
  rememberTool(state: ToolStateView): Promise<void>;
  report(error: GlintError): void;
}

export type EditorNotice =
  | { readonly kind: 'error'; readonly error: GlintError }
  | { readonly kind: 'copied' }
  | { readonly kind: 'saved'; readonly fileName: string };

export interface EditorState {
  readonly phase: 'loading' | 'ready' | 'failed';
  readonly failure: GlintError | null;
  readonly platform: Platform;
  readonly snapshot: EngineSnapshot;
  readonly size: ViewSize;
  readonly zoom: number;
  readonly crop: ShownCrop | null;
  readonly exporting: boolean;
  readonly notice: EditorNotice | null;
}

interface OpenImage {
  readonly view: EditorView;
  readonly workspace: EditorWorkspace;
}

interface SavedDoc {
  readonly revision: number;
  readonly doc: AnnotationDoc;
}

interface Settled extends SavedDoc {
  readonly open: OpenImage;
  readonly delivered: boolean;
}

export const MAX_IMAGE_FILE_BYTES = 128 * 1024 * 1024;

const REPEATING_KEYS: ReadonlySet<EditorKey['kind']> = new Set([
  'undo',
  'redo',
  'zoom-in',
  'zoom-out',
]);

export const initialState: EditorState = {
  phase: 'loading',
  failure: null,
  platform: 'macos',
  snapshot: {
    tool: 'select',
    style: { color: PALETTE.gold, stroke: STROKE_PT.default, fontSizePt: 18, mosaicIntensity: 6 },
    canUndo: false,
    canRedo: false,
    shapeCount: 0,
    editingText: null,
    selected: null,
    canDelete: false,
    textPending: false,
    selectedArrow: null,
    selectedStroke: null,
  },
  size: { width: 0, height: 0 },
  zoom: 1,
  crop: null,
  exporting: false,
  notice: null,
};

export class EditorSession {
  readonly root: HTMLElement;
  private readonly bridge: EditorBridge;
  private readonly textLabel: () => string;
  private readonly listeners = new Set<(view: EditorState) => void>();
  private readonly reporter: DirtyReporter;
  private readonly strokeDrag = new StrokeDrag();
  private readonly failedSaves = new Map<number, AnnotationDoc>();
  private current: EditorState = initialState;
  private open: OpenImage | null = null;
  private canvas: CanvasSize = { width: 1, height: 1, pixelRatio: 1 };
  private started = false;
  private disposed = false;
  private doc: AnnotationDoc | null = null;
  private textPending = false;
  private revision = 0;
  private baseline: SavedDoc | null = null;
  private undelivered: GlintError | null = null;
  private exporting: Promise<boolean> | null = null;
  private closing: Promise<void> | null = null;
  private picking = false;
  private inserts: Promise<void> = Promise.resolve();
  private pendingInserts = 0;
  private failedInserts = 0;
  private chosenTool: LastToolId | null = null;
  private remembered: ToolStateView | null = null;
  private newerTools: ToolDefaultsView | null = null;

  constructor(root: HTMLElement, bridge: EditorBridge, textLabel: () => string) {
    this.root = root;
    this.bridge = bridge;
    this.textLabel = textLabel;
    this.reporter = new DirtyReporter(
      ({ revision, dirty }) => bridge.dirty(revision, dirty),
      (error) => {
        this.undelivered = toGlintError(error);
        bridge.report(this.undelivered);
      },
    );
  }

  get view(): EditorState {
    return this.current;
  }

  subscribe(listener: (view: EditorState) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  async start(): Promise<void> {
    if (this.started) return;
    this.started = true;
    try {
      await this.load();
    } catch (error) {
      this.fail(error);
      return;
    }
    await twoAnimationFrames();
    if (!this.open) return;
    try {
      await this.bridge.painted();
    } catch (error) {
      this.bridge.report(toGlintError(error));
    }
  }

  fail(cause: unknown): void {
    const failure = toGlintError(cause);
    this.bridge.report(failure);
    this.update({ phase: 'failed', failure });
  }

  dispose(): void {
    this.disposed = true;
    this.open?.workspace.dispose();
    this.open = null;
    this.listeners.clear();
  }

  resize(size: CanvasSize): void {
    this.canvas = size;
    this.open?.workspace.resize(size);
    this.sync();
  }

  async exportImage(action: EditorExportAction, thenClose = false): Promise<void> {
    if (!this.open || this.exporting) return;
    this.update({ exporting: true, notice: null });
    this.exporting = this.runExport(action, thenClose).finally(() => {
      this.exporting = null;
      this.update({ exporting: false });
    });
    if (await this.exporting) await this.closeIfUnchanged();
  }

  async close(): Promise<void> {
    if (!this.open) {
      await this.requestClose();
      return;
    }
    this.closing ??= this.settleAndClose().finally(() => {
      this.closing = null;
    });
    await this.closing;
  }

  async saveRequested({ thenClose }: EditorSaveRequestedEvent): Promise<void> {
    if (thenClose) this.cancelCrop();
    do {
      await this.exporting;
      if (!(await this.settle())) return;
    } while (this.exporting);
    if (thenClose && !this.dirty) await this.close();
    else await this.exportImage('save', thenClose);
  }

  async savedLater({ revision, fileName, close }: EditorSavedEvent): Promise<void> {
    if (!this.open) return;
    const doc = this.failedSaves.get(revision);
    if (!doc) {
      this.report();
      return;
    }
    this.applySave({ revision, doc }, fileName);
    if (close) await this.closeIfUnchanged();
  }

  async pickImage(): Promise<void> {
    if (!this.open || this.picking) return;
    this.picking = true;
    this.dismissNotice();
    try {
      const bytes = await this.bridge.pickImage();
      void this.insert(() => Promise.resolve(bytes));
    } catch (error) {
      this.showInsertProblem(error);
    } finally {
      this.picking = false;
    }
    await this.inserts;
  }

  async insertFile(file: File): Promise<void> {
    if (!this.open) return;
    this.dismissNotice();
    if (!file.type.startsWith('image/') || file.size > MAX_IMAGE_FILE_BYTES) {
      this.showError(imageInvalid());
      return;
    }
    await this.insert(() => file.arrayBuffer());
  }

  dismissNotice(): void {
    if (this.current.notice) this.update({ notice: null });
  }

  toolsChanged(tools: ToolDefaultsView): void {
    this.newerTools = tools;
    if (!this.open) return;
    const { view, workspace } = this.open;
    this.open = { workspace, view: { ...view, tools } };
    workspace.retina2x = tools.saveRetina2x;
    applyToolDefaults(workspace.engine, view.tools, tools);
  }

  selectTool(tool: ToolId): void {
    if (!this.open) return;
    if (tool === 'image') {
      void this.pickImage();
      return;
    }
    this.chosenTool = rememberable(tool) ?? this.chosenTool;
    this.open.workspace.selectTool(tool);
  }

  setColor(hex: string): void {
    this.open?.workspace.engine.setColor(hex);
  }

  setStroke(pt: number): void {
    if (!this.open) return;
    const { view, workspace } = this.open;
    this.strokeDrag.commit(workspace.engine, pt);
    this.rememberTool(view, workspace.engine.snapshot);
  }

  previewStroke(pt: number): void {
    if (this.open) this.strokeDrag.preview(this.open.workspace.engine, pt);
  }

  setArrowStyle(style: ArrowStyle): void {
    if (this.open) restyleSelectedArrow(this.open.workspace.engine, style);
  }

  undo(): void {
    this.open?.workspace.engine.undo();
  }

  redo(): void {
    this.open?.workspace.engine.redo();
  }

  applyCrop(): void {
    this.open?.workspace.applyCrop();
  }

  cancelCrop(): void {
    this.open?.workspace.cancelCrop();
  }

  zoomIn(): void {
    this.open?.workspace.zoomStep(1);
  }

  zoomOut(): void {
    this.open?.workspace.zoomStep(-1);
  }

  zoomToFit(): void {
    this.open?.workspace.zoomToFit();
  }

  pointerDown(input: CanvasPointer): void {
    this.open?.workspace.pointerDown(input);
  }

  pointerMove(input: CanvasPointer): void {
    this.open?.workspace.pointerMove(input);
  }

  pointerUp(input: CanvasPointer): void {
    this.open?.workspace.pointerUp(input);
  }

  pointerCancel(): void {
    this.open?.workspace.pointerCancel();
  }

  wheel(input: WheelLike & Pt & { zooms: boolean }): void {
    this.open?.workspace.wheel(input);
  }

  pinch(factor: number, anchor: Pt): void {
    this.open?.workspace.zoomBy(factor, anchor);
  }

  keyDown(event: KeyboardEvent): void {
    if (!this.open || event.isComposing || activatesButton(event)) return;
    const { view, workspace } = this.open;
    const textFocused = isTextField(event.target);
    if (event.key === ' ' && !textFocused) {
      event.preventDefault();
      workspace.holdPanKey(true);
      return;
    }
    const action = editorKey(event, {
      cropping: workspace.crop !== null,
      textFocused,
      toolKeys: view.tools.toolKeys,
      platform: view.platform,
    });
    if (action.kind === 'none') return;
    event.preventDefault();
    if (!event.repeat || REPEATING_KEYS.has(action.kind)) this.perform(workspace, action);
  }

  keyUp(event: KeyboardEvent): void {
    if (event.key === ' ') this.releaseSpace();
  }

  releaseSpace(): void {
    this.open?.workspace.holdPanKey(false);
  }

  private get dirty(): boolean {
    if (!this.doc || !this.baseline) return false;
    if (this.textPending || this.pendingInserts > 0) return true;
    return !sameContent(this.baseline.doc, this.doc);
  }

  private get unchanged(): boolean {
    if (!this.open || this.exporting || this.picking || this.dirty) return false;
    const { workspace } = this.open;
    return !workspace.busy && workspace.engine.snapshot.editingText === null;
  }

  private async load(): Promise<void> {
    const opened = await this.bridge.open();
    const { shotId, width, height } = opened;
    const frame = await loadFrame(shotPixelsUrl(shotId), { width, height, encoding: 'rgba8' });
    if (this.disposed) {
      frame.release();
      return;
    }
    const tools = this.newerTools ?? opened.tools;
    const view = { ...opened, tools };
    const workspace = new EditorWorkspace({
      root: this.root,
      view,
      frame,
      size: this.canvas,
      textLabel: this.textLabel,
      onChange: () => this.sync(),
    });
    this.doc = workspace.engine.doc;
    this.baseline = { revision: 0, doc: this.doc };
    this.chosenTool = tools.tool;
    this.remembered = { tool: tools.tool, color: tools.color, stroke: tools.stroke };
    this.open = { view, workspace };
    this.update({ phase: 'ready', platform: view.platform });
    this.sync();
    this.loadFont();
  }

  private loadFont(): void {
    document.fonts?.load(`700 16px ${ANNOTATION_FONT_FAMILY}`).catch((error: unknown) => {
      this.bridge.report(toGlintError(error));
    });
  }

  private sync(): void {
    if (!this.open) return;
    const { engine, bounds, zoom, crop } = this.open.workspace;
    const { doc, snapshot } = engine;
    if (doc !== this.doc || snapshot.textPending !== this.textPending) {
      this.doc = doc;
      this.textPending = snapshot.textPending;
      this.raiseRevision();
    }
    const { current } = this;
    const { width, height } = bounds;
    const sameTool = sameSnapshot(snapshot, current.snapshot);
    const sameSize = width === current.size.width && height === current.size.height;
    if (sameTool && sameSize && zoom === current.zoom && crop === current.crop) return;
    this.update({
      snapshot: sameTool ? current.snapshot : snapshot,
      size: sameSize ? current.size : { width, height },
      zoom,
      crop,
    });
    this.rememberTool(this.open.view, snapshot);
  }

  private rememberTool({ tools }: EditorView, snapshot: EngineSnapshot): void {
    if (!tools.rememberLastTool || !this.remembered) return;
    const { color } = snapshot.style;
    const stroke = this.strokeDrag.committedStroke(snapshot);
    const state = { tool: this.chosenTool, color, stroke };
    if (sameToolState(state, this.remembered)) return;
    this.remembered = state;
    this.bridge.rememberTool(state).catch((error: unknown) => {
      this.bridge.report(toGlintError(error));
    });
  }

  private raiseRevision(): void {
    this.revision += 1;
    this.report();
  }

  private report(): void {
    this.reporter.report({ revision: this.revision, dirty: this.dirty });
  }

  private async settle(): Promise<Settled | null> {
    const { failedInserts } = this;
    for (;;) {
      await this.inserts;
      const delivered = await this.reporter.settled();
      if (!this.open || this.failedInserts !== failedInserts) return null;
      if (this.pendingInserts > 0 || !this.reporter.idle) continue;
      const { engine } = this.open.workspace;
      engine.endTextEdit();
      if (!this.reporter.idle) continue;
      return { open: this.open, doc: engine.doc, revision: this.revision, delivered };
    }
  }

  private async runExport(action: EditorExportAction, thenClose: boolean): Promise<boolean> {
    const settled = await this.settle();
    if (!settled) return false;
    const { open, doc, revision } = settled;
    try {
      const startedAt = performance.now();
      const { data, width, height } = await open.workspace.exportImage(doc);
      const exportMs = performance.now() - startedAt;
      const { scale } = open.view;
      const meta = { width, height, scale, revision, action, thenClose };
      const result = await this.bridge.exportImage(meta, data, exportMs);
      if (!this.open) return false;
      if (result.kind === 'copied') {
        this.update({ notice: { kind: 'copied' } });
        return false;
      }
      this.applySave({ revision, doc }, result.fileName);
      return result.close;
    } catch (error) {
      const problem = toGlintError(error);
      if (problem.code === 'dialog-cancelled') return false;
      if (action !== 'copy') this.failedSaves.set(revision, doc);
      this.showError(problem);
      return false;
    }
  }

  private applySave(saved: SavedDoc, fileName: string): void {
    this.baseline = saved;
    for (const revision of this.failedSaves.keys()) {
      if (revision <= saved.revision) this.failedSaves.delete(revision);
    }
    this.report();
    this.update({ notice: { kind: 'saved', fileName } });
  }

  private async closeIfUnchanged(): Promise<void> {
    if (this.closing) {
      await this.closing;
      return;
    }
    if (!this.unchanged) return;
    await this.reporter.settled();
    if (this.unchanged) await this.close();
  }

  private async settleAndClose(): Promise<void> {
    while (this.exporting) await this.exporting;
    const settled = await this.settle();
    if (!settled) return;
    if (this.dirty && !settled.delivered) {
      this.showError(this.undelivered ?? internalError());
      return;
    }
    await this.requestClose();
  }

  private async requestClose(): Promise<void> {
    try {
      await this.bridge.close();
    } catch (error) {
      this.showError(error);
    }
  }

  private async insert(read: () => Promise<ArrayBuffer>): Promise<void> {
    this.pendingInserts += 1;
    this.raiseRevision();
    this.inserts = this.inserts.then(() => this.insertNow(read));
    await this.inserts;
  }

  private async insertNow(read: () => Promise<ArrayBuffer>): Promise<void> {
    try {
      const bytes = await read();
      if (!this.open) return;
      const { workspace } = this.open;
      await insertImage(workspace, bytes, () => workspace.visibleArea);
    } catch (error) {
      this.failedInserts += 1;
      this.showInsertProblem(error);
    } finally {
      this.pendingInserts -= 1;
      if (this.open) this.raiseRevision();
    }
  }

  private showInsertProblem(cause: unknown): void {
    const problem = insertProblem(cause);
    if (problem) this.showError(problem);
  }

  private showError(cause: unknown): void {
    if (this.disposed) return;
    const error = toGlintError(cause);
    this.bridge.report(error);
    this.update({ notice: { kind: 'error', error } });
  }

  private perform(workspace: EditorWorkspace, action: EditorKey): void {
    switch (action.kind) {
      case 'undo':
        return this.undo();
      case 'redo':
        return this.redo();
      case 'copy':
        return void this.exportImage('copy');
      case 'save':
        return void this.exportImage('save');
      case 'save-as':
        return void this.exportImage('saveAs');
      case 'close':
        return void this.close();
      case 'zoom-in':
        return this.zoomIn();
      case 'zoom-out':
        return this.zoomOut();
      case 'zoom-fit':
        return this.zoomToFit();
      case 'zoom-actual':
        return workspace.zoomToActualSize();
      case 'delete':
        return workspace.engine.deleteSelected();
      case 'crop-apply':
        return this.applyCrop();
      case 'crop-cancel':
        return this.cancelCrop();
      case 'clear-selection':
        return workspace.clearSelection();
      case 'tool':
        return this.selectTool(action.tool);
      case 'none':
        return;
    }
  }

  private update(change: Partial<EditorState>): void {
    this.current = { ...this.current, ...change };
    for (const listener of this.listeners) listener(this.current);
  }
}

export async function connectEditorEvents(session: EditorSession): Promise<() => void> {
  const stops = await Promise.all([
    onEvent('editor:save-requested', (event) => void session.saveRequested(event)),
    onEvent('editor:saved', (event) => void session.savedLater(event)),
    onEvent('tools:changed', (tools) => session.toolsChanged(tools)),
  ]);
  return () => {
    for (const stop of stops) stop();
  };
}
