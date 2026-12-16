import Konva from 'konva';
import {
  AnnotationEngine,
  AssetStore,
  ChromeRenderer,
  KonvaRenderer,
  PALETTE,
  STROKE_PT,
  TextEditorOverlay,
  clampPt,
  emptyDoc,
  exportSelection,
  normalizeBox,
} from '../../annotation';
import type {
  AnnotationDoc,
  ArrowStyle,
  Box,
  EngineSnapshot,
  ExportedBitmap,
  Platform,
  Pt,
  ShapePreview,
  ToolId,
} from '../../annotation';
import { loadFrame, type LoadedFrame } from '../../annotation-ui/frame-loader';
import {
  applyToolDefaults,
  fillLayer,
  offscreenStage,
  rememberable,
  restyleSelectedArrow,
  sameSnapshot,
  sameToolState,
  StrokeDrag,
} from '../../annotation-ui/host';
import { insertImage, insertProblem } from '../../annotation-ui/insert-image';
import {
  activatesButton,
  hasPrimaryModifier,
  isTextField,
  modifiers,
  pressesLetter,
} from '../../annotation-ui/keys';
import { stageGeometry, type StageGeometry } from '../../annotation-ui/placement';
import {
  MIN_SELECTION_PX,
  clearSel,
  handleCursors,
  hitTest,
  initialSel,
  isClick,
  selDown,
  selMove,
  selUp,
  type Hit,
  type SelState,
} from '../../annotation-ui/selection-machine';
import { toGlintError, type GlintError } from '../../ipc/errors';
import { onEvent } from '../../ipc/events';
import { frameUrl } from '../../ipc/frame-url';
import type {
  CaptureBeginEvent,
  CaptureEndEvent,
  CaptureIntent,
  CaptureReadingEvent,
  FinishAction,
  FinishMetaView,
  FinishOutcomeView,
  SelectionClaimedEvent,
  ToolDefaultsView,
  ToolStateView,
  WindowRectView,
} from '../../ipc/types';
import { twoAnimationFrames } from '../animation-frames';
import { overlayKey, type OverlayKey } from './selection/keyboard';
import { nextWindow, windowAt } from './selection/window-pick';

export interface OverlayBridge {
  painted(captureId: number, monitorId: number): Promise<void>;
  cancel(captureId: number): Promise<void>;
  finish(meta: FinishMetaView, rgba: Uint8Array, exportMs: number): Promise<FinishOutcomeView>;
  pickImage(): Promise<ArrayBuffer>;
  claim(captureId: number, monitorId: number): Promise<void>;
  rememberTool(state: ToolStateView): Promise<void>;
  report(error: GlintError): void;
}

export interface OverlayCapture {
  scale: number;
  monitor: Box;
  platform: Platform;
  source: CanvasImageSource;
}

export type ReadingPlace = 'here' | 'elsewhere';

export interface WindowPlace {
  n: number;
  total: number;
  width: number;
  height: number;
}

export interface KeyboardView {
  at: Pt;
  window: WindowPlace | null;
}

export interface OverlayView {
  capture: OverlayCapture | null;
  snapshot: EngineSnapshot;
  selection: SelState;
  pointer: Pt | null;
  error: GlintError | null;
  intent: CaptureIntent;
  reading: ReadingPlace | null;
  hoveredWindow: Box | null;
  keyboard: KeyboardView | null;
}

export interface PointerInput {
  clientX: number;
  clientY: number;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  ctrlKey: boolean;
}

export const idleView: Readonly<OverlayView> = {
  capture: null,
  snapshot: {
    tool: null,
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
  selection: initialSel,
  pointer: null,
  error: null,
  intent: 'capture',
  reading: null,
  hoveredWindow: null,
  keyboard: null,
};

interface KeyboardStart {
  at: Pt;
  corner: Pt | null;
  window: WindowRectView | null;
}

interface Run {
  readonly event: CaptureBeginEvent;
  readonly bounds: Box;
  readonly engine: AnnotationEngine;
  readonly assets: AssetStore;
  readonly stage: Konva.Stage;
  readonly geometry: StageGeometry;
  readonly renderer: KonvaRenderer;
  readonly text: TextEditorOverlay;
  readonly layers: readonly HTMLElement[];
  tools: ToolDefaultsView;
  chrome: ChromeRenderer | null;
  textArea: HTMLTextAreaElement | null;
  frame: LoadedFrame | null;
  drag: 'none' | 'select' | 'draw';
  cursor: Pt | null;
  pressedAt: Pt | null;
  hovered: WindowRectView | null;
  keyboard: KeyboardStart | null;
  pickedWindow: Box | null;
  ownsSelection: boolean;
  inserting: boolean;
  finish: 'open' | 'exporting' | 'sent' | 'reading';
  readRect: Box | null;
  cancelling: boolean;
  remembered: ToolStateView;
  readonly strokeDrag: StrokeDrag;
}

const HANDLE_TARGET_CSS_PX = 36;
const REACH_WHILE_DRAWING_CSS_PX = 9;
const ONCE_PER_PRESS: ReadonlySet<OverlayKey['kind']> = new Set([
  'corner',
  'take-window',
  'confirm',
]);

function cursorFor(hit: Hit, tool: ToolId | null): string {
  if (hit.kind === 'handle') return handleCursors[hit.handle];
  if (tool === 'select') return 'default';
  return hit.kind === 'inside' && !tool ? 'move' : 'crosshair';
}

function boxOf({ x, y, width, height }: Box): Box {
  return { x, y, width, height };
}

function sameBox(a: Box, b: Box): boolean {
  return a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;
}

function selectedSel(rect: Box): SelState {
  return { ...initialSel, phase: 'selected', rect };
}

function centreOf({ x, y, width, height }: Box): Pt {
  return { x: x + width / 2, y: y + height / 2 };
}

function creatingSel(corner: Pt, at: Pt): SelState {
  return { ...initialSel, phase: 'creating', anchor: corner, rect: normalizeBox(corner, at) };
}

function isInactive(error: unknown): boolean {
  return toGlintError(error).code === 'capture-inactive';
}

function roundPt(p: Pt): Pt {
  return { x: Math.round(p.x), y: Math.round(p.y) };
}

function addLayer(stage: Konva.Stage, { contentScale, pixelRatio }: StageGeometry): Konva.Layer {
  const layer = new Konva.Layer({ listening: false, scaleX: contentScale, scaleY: contentScale });
  layer.getCanvas().setPixelRatio(pixelRatio);
  stage.add(layer);
  return layer;
}

export class OverlaySession {
  readonly root: HTMLElement;
  private readonly bridge: OverlayBridge;
  private readonly textLabel: () => string;
  private readonly listeners = new Set<(view: OverlayView) => void>();
  private current: OverlayView = idleView;
  private run: Run | null = null;
  private readCaptureId: number | null = null;

  constructor(root: HTMLElement, bridge: OverlayBridge, textLabel: () => string) {
    this.root = root;
    this.bridge = bridge;
    this.textLabel = textLabel;
  }

  get view(): OverlayView {
    return this.current;
  }

  subscribe(listener: (view: OverlayView) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  async begin(event: CaptureBeginEvent): Promise<void> {
    if (event.captureId === this.readCaptureId) return;
    this.end();
    const run = this.open(event);
    this.run = run;
    const { captureId, monitor } = event;
    try {
      const frame = await loadFrame(frameUrl(captureId, monitor.id), event.frame);
      if (this.run !== run) {
        frame.release();
        return;
      }
      run.frame = frame;
      run.renderer.setFrame(frame.source, frame.pixels);
      run.renderer.render(emptyDoc, null);
      this.update({
        capture: {
          scale: monitor.scale,
          monitor: { x: 0, y: 0, width: monitor.logical.width, height: monitor.logical.height },
          platform: event.platform,
          source: frame.source,
        },
      });
      await twoAnimationFrames();
      if (this.run === run) await this.bridge.painted(captureId, monitor.id);
    } catch (error) {
      await this.abort(run, error);
    }
  }

  captureEnded(event: CaptureEndEvent): void {
    if (this.run?.event.captureId === event.captureId) this.end();
  }

  captureReading({ captureId }: CaptureReadingEvent): void {
    this.readCaptureId = captureId;
    const run = this.run;
    if (!run || run.event.captureId !== captureId || run.finish === 'reading') return;
    this.pointerCancel();
    run.engine.cancelText();
    run.finish = 'reading';
    run.cursor = null;
    this.root.style.cursor = 'default';
    const { readRect } = run;
    this.setSelection(readRect ? selectedSel(readRect) : clearSel());
    this.update({ reading: readRect ? 'here' : 'elsewhere' });
  }

  selectionClaimed(event: SelectionClaimedEvent): void {
    const run = this.run;
    if (!run || run.event.captureId !== event.captureId) return;
    if (run.event.monitor.id === event.monitorId || run.finish === 'reading') return;
    run.ownsSelection = false;
    run.drag = 'none';
    run.cursor = null;
    run.engine.cancelText();
    this.setSelection(clearSel());
  }

  toolsChanged(tools: ToolDefaultsView): void {
    const run = this.run;
    if (!run) return;
    const before = run.tools;
    run.tools = tools;
    applyToolDefaults(run.engine, before, tools);
  }

  end(): void {
    const run = this.run;
    if (!run) return;
    this.run = null;
    run.engine.dispose();
    run.text.close();
    run.renderer.destroy();
    run.chrome?.destroy();
    run.stage.destroy();
    run.assets.dispose();
    run.frame?.release();
    for (const layer of run.layers) layer.remove();
    this.update(idleView);
  }

  async fail(error: unknown): Promise<void> {
    if (this.run) await this.abort(this.run, error);
    else this.bridge.report(toGlintError(error));
  }

  async cancel(): Promise<void> {
    const run = this.run;
    if (!run || run.cancelling) return;
    run.cancelling = true;
    try {
      await this.bridge.cancel(run.event.captureId);
      if (this.run === run) this.end();
    } catch (error) {
      run.cancelling = false;
      this.showError(run, error);
    }
  }

  async finish(action: FinishAction): Promise<void> {
    const run = this.run;
    const rect = this.current.selection.rect;
    if (!run?.frame || !rect || run.finish !== 'open') return;
    run.finish = 'exporting';
    const source = run.pickedWindow && sameBox(rect, run.pickedWindow) ? 'window' : 'area';
    run.text.commit();
    let exported: ExportedBitmap;
    const started = performance.now();
    try {
      exported = await exportSelection(
        {
          frame: run.frame.pixels,
          selection: rect,
          doc: run.engine.doc,
          scale: run.event.monitor.scale,
          retina2x: run.tools.saveRetina2x,
          assets: run.assets,
        },
        offscreenStage,
      );
    } catch (error) {
      if (run.finish === 'exporting') run.finish = 'open';
      this.showError(run, error);
      return;
    }
    const exportMs = performance.now() - started;
    if (this.run !== run || run.finish !== 'exporting') return;
    run.finish = 'sent';
    if (action === 'ocr') run.readRect = rect;
    try {
      const { data, width, height } = exported;
      const { captureId, monitor } = run.event;
      await this.bridge.finish(
        { capture: captureId, monitor: monitor.id, width, height, action, rect, source },
        data,
        exportMs,
      );
      if (this.run === run) this.end();
    } catch (error) {
      if (isInactive(error)) this.bridge.report(toGlintError(error));
      else this.showError(run, error);
    }
  }

  async claimSelection(): Promise<void> {
    const run = this.run;
    if (!run || run.ownsSelection) return;
    run.ownsSelection = true;
    try {
      await this.bridge.claim(run.event.captureId, run.event.monitor.id);
    } catch (error) {
      run.ownsSelection = false;
      this.bridge.report(toGlintError(error));
      if (isInactive(error)) this.captureReading(run.event);
    }
  }

  async insertImage(): Promise<void> {
    const run = this.interactive();
    const { rect } = this.current.selection;
    if (!run || !rect || run.inserting) return;
    run.inserting = true;
    this.dismissInsertProblem();
    try {
      const bytes = await this.bridge.pickImage();
      if (this.interactive() !== run || !this.current.selection.rect) return;
      await insertImage(run, bytes, () => this.current.selection.rect ?? rect);
    } catch (error) {
      const problem = insertProblem(error);
      if (problem && this.run === run) this.showError(run, problem);
    } finally {
      run.inserting = false;
    }
  }

  pointerDown(input: PointerInput): void {
    const run = this.interactive();
    if (!run) return;
    this.dismissInsertProblem();
    const p = this.trackPointer(run, input);
    const { selection } = this.current;
    const hit = this.hit(run, p);
    if (this.activeTool() && hit.kind !== 'handle') {
      run.drag = 'draw';
      run.engine.pointerDown(p, modifiers(input));
      return;
    }
    run.drag = 'select';
    run.pressedAt = null;
    if (hit.kind === 'outside') {
      run.pressedAt = run.cursor;
      run.pickedWindow = null;
      void this.claimSelection();
    }
    this.update({ selection: selDown(selection, p, hit), pointer: p });
    this.refreshHover(run);
  }

  pointerMove(input: PointerInput): void {
    const run = this.interactive();
    if (!run) return;
    const p = this.trackPointer(run, input);
    if (run.drag === 'draw') {
      run.engine.pointerMove(p, modifiers(input));
      return;
    }
    if (run.drag === 'select') {
      const selection = selMove(this.current.selection, p, modifiers(input), run.bounds);
      this.update({ selection, pointer: p });
    } else {
      this.root.style.cursor = cursorFor(this.hit(run, p), this.activeTool());
    }
    this.refreshHover(run);
  }

  pointerLeave(): void {
    const run = this.run;
    if (!run) return;
    run.cursor = null;
    this.refreshHover(run);
  }

  pointerUp(input: PointerInput): void {
    const run = this.interactive();
    if (!run) return;
    const p = this.trackPointer(run, input);
    const { drag } = run;
    run.drag = 'none';
    if (drag === 'draw') {
      run.engine.pointerUp(p, modifiers(input));
    } else if (drag === 'select') {
      const clicked = this.isClicking(run);
      const released = selUp(this.current.selection, p, modifiers(input), run.bounds);
      if (clicked) this.selectWindowOrCancel(run);
      else if (released.cancelled) this.keepStartOrCancel();
      else this.setSelection(released.state);
    }
  }

  pointerCancel(): void {
    const run = this.run;
    if (!run) return;
    const { drag } = run;
    run.drag = 'none';
    if (drag === 'draw') {
      run.engine.setTool(run.engine.snapshot.tool);
    } else if (drag === 'select') {
      this.restoreStart();
    }
  }

  keyDown(event: KeyboardEvent): void {
    const run = this.run;
    if (!run || run.finish === 'exporting' || event.isComposing) return;
    const { platform, monitor } = run.event;
    const textFocused = isTextField(event.target);
    if (!textFocused && hasPrimaryModifier(event, platform) && pressesLetter(event, 'A')) {
      event.preventDefault();
      return;
    }
    if (activatesButton(event)) return;
    if (run.finish === 'reading') {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      void this.cancel();
      return;
    }
    const corner = Boolean(run.keyboard?.corner);
    const action = overlayKey(event, {
      rect: corner ? null : this.current.selection.rect,
      corner,
      bounds: run.bounds,
      tool: corner ? null : this.activeTool(),
      textFocused,
      toolKeys: run.tools.toolKeys,
      platform,
      scale: monitor.scale,
      intent: run.event.intent,
    });
    if (action.kind === 'none') return;
    if (event.repeat && ONCE_PER_PRESS.has(action.kind)) return;
    if (this.perform(run, action)) event.preventDefault();
  }

  toggleTool(tool: ToolId): void {
    if (tool === 'image') {
      void this.insertImage();
      return;
    }
    const engine = this.interactive()?.engine;
    engine?.setTool(engine.snapshot.tool === tool ? null : tool);
  }

  setColor(hex: string): void {
    this.interactive()?.engine.setColor(hex);
  }

  setStroke(pt: number): void {
    const run = this.interactive();
    if (!run) return;
    run.strokeDrag.commit(run.engine, pt);
    this.rememberTool(run, run.engine.snapshot);
  }

  previewStroke(pt: number): void {
    const run = this.interactive();
    run?.strokeDrag.preview(run.engine, pt);
  }

  setArrowStyle(style: ArrowStyle): void {
    const engine = this.interactive()?.engine;
    if (engine) restyleSelectedArrow(engine, style);
  }

  undo(): void {
    this.interactive()?.engine.undo();
  }

  private open(event: CaptureBeginEvent): Run {
    const { monitor, frame, tools } = event;
    const geometry = stageGeometry({
      logicalWidth: monitor.logical.width,
      logicalHeight: monitor.logical.height,
      scale: monitor.scale,
    });
    const container = fillLayer(this.root);
    const textHost = fillLayer(this.root);
    textHost.style.pointerEvents = 'none';
    const stage = new Konva.Stage({
      container: container as HTMLDivElement,
      width: geometry.cssWidth,
      height: geometry.cssHeight,
      listening: false,
    });
    const layer = addLayer(stage, geometry);
    const assets = new AssetStore();
    const bounds = { x: 0, y: 0, width: frame.width, height: frame.height };
    const { tool, color, stroke, fontSizePt, mosaicIntensity, mosaicMode, arrowStyle } = tools;
    const { intent } = event;
    const engine = new AnnotationEngine({
      scale: monitor.scale,
      bounds,
      tool: intent === 'text' ? null : tool,
      style: { color, stroke, fontSizePt, mosaicIntensity, mosaicMode, arrowStyle },
      assets,
    });
    const text = new TextEditorOverlay(textHost);
    const run: Run = {
      event,
      bounds,
      engine,
      assets,
      stage,
      geometry,
      renderer: new KonvaRenderer(layer, { scale: monitor.scale, assets }),
      text,
      layers: [container, textHost],
      tools,
      chrome: null,
      textArea: null,
      frame: null,
      drag: 'none',
      cursor: null,
      pressedAt: null,
      hovered: null,
      keyboard: null,
      pickedWindow: null,
      ownsSelection: false,
      inserting: false,
      finish: 'open',
      readRect: null,
      cancelling: false,
      remembered: { tool, color, stroke },
      strokeDrag: new StrokeDrag(),
    };
    engine.setTextFlush(() => text.commit());
    engine.subscribe((snapshot, doc, preview) => this.onEngine(run, snapshot, doc, preview));
    this.root.style.cursor = 'crosshair';
    this.update({ ...idleView, snapshot: engine.snapshot, intent });
    return run;
  }

  private onEngine(
    run: Run,
    snapshot: EngineSnapshot,
    doc: AnnotationDoc,
    preview: ShapePreview | null,
  ): void {
    run.renderer.render(doc, preview);
    this.showFrameOf(run);
    this.renderChrome(run, preview);
    this.syncTextEditor(run, snapshot);
    if (sameSnapshot(snapshot, this.current.snapshot)) return;
    this.update({ snapshot });
    this.rememberTool(run, snapshot);
  }

  private showFrameOf(run: Run): void {
    const { capture } = this.current;
    const source = run.renderer.shownFrame;
    if (!capture || !source || source === capture.source) return;
    this.update({ capture: { ...capture, source } });
  }

  private renderChrome(run: Run, preview: ShapePreview | null): void {
    const { doc, snapshot } = run.engine;
    const selected = this.current.selection.rect ? snapshot.selected : null;
    if (selected === null && !run.chrome) return;
    run.chrome ??= new ChromeRenderer(addLayer(run.stage, run.geometry), {
      scale: run.event.monitor.scale,
    });
    run.chrome.render(doc, preview, selected);
  }

  private syncTextEditor(run: Run, snapshot: EngineSnapshot): void {
    const { editingText, style } = snapshot;
    if (!editingText) {
      run.text.close();
      run.textArea = null;
      return;
    }
    if (run.text.isOpen && run.textArea) {
      Object.assign(run.textArea.style, { color: style.color, caretColor: style.color });
      return;
    }
    const { scale } = run.event.monitor;
    const area = run.text.open({
      cssX: editingText.x / scale,
      cssY: editingText.y / scale,
      fontCssPx: style.fontSizePt,
      color: style.color,
      onInput: (hasText) => run.engine.textInput(hasText),
      onCommit: (value) => run.engine.commitText(value),
      onCancel: () => run.engine.cancelText(),
    });
    area.setAttribute('aria-label', this.textLabel());
    area.style.pointerEvents = 'auto';
    run.textArea = area;
  }

  private rememberTool(run: Run, snapshot: EngineSnapshot): void {
    if (!run.tools.rememberLastTool) return;
    const state: ToolStateView = {
      tool: rememberable(snapshot.tool) ?? run.remembered.tool,
      color: snapshot.style.color,
      stroke: run.strokeDrag.committedStroke(snapshot),
    };
    if (sameToolState(state, run.remembered)) return;
    run.remembered = state;
    this.bridge.rememberTool(state).catch((error: unknown) => {
      this.bridge.report(toGlintError(error));
    });
  }

  private perform(run: Run, action: OverlayKey): boolean {
    if (action.kind === 'close') {
      void this.cancel();
    } else if (action.kind === 'clear-selection' && run.keyboard) {
      this.aimAt(run, run.keyboard.at, null);
    } else if (action.kind === 'clear-selection') {
      run.drag = 'none';
      this.setSelection(clearSel());
    } else if (action.kind === 'deselect-tool') {
      run.drag = 'none';
      run.engine.setTool(null);
    } else if (run.drag !== 'none' || !run.frame) {
      return true;
    } else if (action.kind === 'aim') {
      const { x, y } = this.startPoint(run);
      const at = clampPt({ x: x + action.dx, y: y + action.dy }, run.bounds);
      this.aimAt(run, at, run.keyboard?.corner ?? null);
    } else if (action.kind === 'corner') {
      return this.setCorner(run);
    } else if (action.kind === 'window') {
      return this.walkWindows(run, action.by);
    } else if (action.kind === 'take-window') {
      if (!run.hovered) return false;
      void this.claimSelection();
      this.selectWindow(run, run.hovered);
    } else if (action.kind === 'rect') {
      this.setSelection(selectedSel(action.rect));
    } else if (action.kind === 'confirm') {
      void this.finish(run.event.intent === 'text' ? 'ocr' : 'done');
    } else if (action.kind === 'copy') {
      void this.finish('copy');
    } else if (action.kind === 'undo') {
      run.engine.undo();
    } else if (action.kind === 'redo') {
      run.engine.redo();
    } else if (action.kind === 'delete') {
      run.engine.deleteSelected();
    } else if (action.kind === 'tool') {
      if (action.tool === 'image') void this.insertImage();
      else run.engine.setTool(action.tool);
    }
    return true;
  }

  private startPoint(run: Run): Pt {
    return run.keyboard?.at ?? roundPt(run.cursor ?? centreOf(run.bounds));
  }

  private aimAt(run: Run, at: Pt, corner: Pt | null): void {
    this.showKeyboard(run, { at, corner, window: corner ? null : this.windowUnder(run, at) });
  }

  private setCorner(run: Run): boolean {
    const at = this.startPoint(run);
    const corner = run.keyboard?.corner;
    if (!corner) {
      run.pickedWindow = null;
      void this.claimSelection();
      this.aimAt(run, at, at);
      return true;
    }
    const rect = normalizeBox(corner, at);
    if (Math.min(rect.width, rect.height) < MIN_SELECTION_PX) return false;
    this.setSelection(selectedSel(rect));
    return true;
  }

  private walkWindows(run: Run, by: 1 | -1): boolean {
    const window = nextWindow(run.event.windows, run.hovered, by);
    if (!window) return false;
    const at = clampPt(roundPt(centreOf(window)), run.bounds);
    this.showKeyboard(run, { at, corner: null, window });
    return true;
  }

  private showKeyboard(run: Run, keyboard: KeyboardStart): void {
    const { at, corner, window } = keyboard;
    run.keyboard = keyboard;
    run.pressedAt = null;
    const selection = corner ? creatingSel(corner, at) : clearSel();
    const { windows } = run.event;
    const place = window && {
      n: windows.indexOf(window) + 1,
      total: windows.length,
      width: window.width,
      height: window.height,
    };
    this.update({
      selection,
      pointer: null,
      keyboard: { at, window: place },
      hoveredWindow: this.highlight(run, selection),
    });
  }

  private interactive(): Run | null {
    const run = this.run;
    const blocked = run?.finish === 'exporting' || run?.finish === 'reading';
    return run?.frame && !blocked ? run : null;
  }

  private activeTool(): ToolId | null {
    const { selection, snapshot } = this.current;
    return selection.rect ? snapshot.tool : null;
  }

  private hit(run: Run, p: Pt): Hit {
    const { scale } = run.event.monitor;
    const maxReachInside = this.activeTool() ? REACH_WHILE_DRAWING_CSS_PX : HANDLE_TARGET_CSS_PX;
    const target = { size: HANDLE_TARGET_CSS_PX * scale, maxReachInside: maxReachInside * scale };
    return hitTest(this.current.selection, p, target, run.bounds);
  }

  private trackPointer(run: Run, input: PointerInput): Pt {
    const { scale } = run.event.monitor;
    run.cursor = clampPt({ x: input.clientX * scale, y: input.clientY * scale }, run.bounds);
    if (run.pressedAt && !isClick(run.pressedAt, run.cursor)) run.pressedAt = null;
    if (run.keyboard) this.setSelection(clearSel());
    return roundPt(run.cursor);
  }

  private setSelection(selection: SelState): void {
    const run = this.run;
    if (!run) return;
    run.keyboard = null;
    const hoveredWindow = this.highlight(run, selection);
    this.update({ selection, pointer: null, keyboard: null, hoveredWindow });
    this.renderChrome(run, null);
  }

  private isClicking(run: Run, selection = this.current.selection): boolean {
    return selection.phase === 'creating' && run.pressedAt !== null;
  }

  private windowUnder(run: Run, p: Pt): WindowRectView | null {
    const { x, y, width, height } = run.bounds;
    const pixels = { x, y, width: width - 1, height: height - 1 };
    return windowAt(run.event.windows, clampPt(p, pixels));
  }

  private windowUnderCursor(run: Run): WindowRectView | null {
    return run.cursor && this.windowUnder(run, roundPt(run.cursor));
  }

  private highlight(run: Run, selection: SelState): Box | null {
    const aiming = !selection.rect || this.isClicking(run, selection);
    const pointed = aiming ? this.windowUnderCursor(run) : null;
    const hovered = run.keyboard ? run.keyboard.window : pointed;
    if (hovered === run.hovered) return this.current.hoveredWindow;
    run.hovered = hovered;
    return hovered && boxOf(hovered);
  }

  private refreshHover(run: Run): void {
    const hoveredWindow = this.highlight(run, this.current.selection);
    if (hoveredWindow !== this.current.hoveredWindow) this.update({ hoveredWindow });
  }

  private restoreStart(): void {
    const { start } = this.current.selection;
    this.setSelection(start ? selectedSel(start) : clearSel());
  }

  private keepStartOrCancel(): void {
    this.restoreStart();
    if (!this.current.selection.rect) void this.cancel();
  }

  private selectWindowOrCancel(run: Run): void {
    const picked = this.windowUnderCursor(run);
    if (!picked) {
      this.setSelection(clearSel());
      void this.cancel();
      return;
    }
    this.selectWindow(run, picked);
  }

  private selectWindow(run: Run, window: WindowRectView): void {
    run.pickedWindow = boxOf(window);
    this.setSelection(selectedSel(run.pickedWindow));
  }

  private dismissInsertProblem(): void {
    if (this.current.error?.code === 'image-invalid') this.update({ error: null });
  }

  private showError(run: Run, cause: unknown): void {
    const error = toGlintError(cause);
    this.bridge.report(error);
    if (this.run === run) this.update({ error });
  }

  private async abort(run: Run, error: unknown): Promise<void> {
    this.bridge.report(toGlintError(error));
    if (this.run === run) await this.cancel();
  }

  private update(change: Partial<OverlayView>): void {
    this.current = { ...this.current, ...change };
    for (const listener of this.listeners) listener(this.current);
  }
}

export async function connectOverlayEvents(
  session: OverlaySession,
  monitorId: number,
): Promise<() => void> {
  const stops = await Promise.all([
    onEvent('capture:begin', (event) => {
      if (event.monitor.id === monitorId) void session.begin(event);
    }),
    onEvent('capture:reading', (event) => session.captureReading(event)),
    onEvent('capture:end', (event) => session.captureEnded(event)),
    onEvent('overlay:selection-claimed', (event) => session.selectionClaimed(event)),
    onEvent('tools:changed', (tools) => session.toolsChanged(tools)),
  ]);
  return () => {
    for (const stop of stops) stop();
  };
}
