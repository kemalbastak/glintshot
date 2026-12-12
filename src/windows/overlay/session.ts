import Konva from 'konva';
import {
  AnnotationEngine,
  KonvaRenderer,
  PALETTE,
  TextEditorOverlay,
  clampPt,
  emptyDoc,
  exportSelection,
} from '../../annotation';
import type {
  AnnotationDoc,
  Box,
  EngineSnapshot,
  ExportedBitmap,
  Modifiers,
  Platform,
  Pt,
  ShapeDraft,
  StrokeLevel,
  ToolId,
} from '../../annotation';
import { toGlintError, type GlintError } from '../../ipc/errors';
import { onEvent } from '../../ipc/events';
import { frameUrl } from '../../ipc/frame-url';
import type {
  CaptureBeginEvent,
  CaptureEndEvent,
  FinishAction,
  FinishMetaView,
  FinishOutcomeView,
  SelectionClaimedEvent,
  ToolStateView,
} from '../../ipc/types';
import { loadFrame, type LoadedFrame } from './frame-loader';
import {
  hasPrimaryModifier,
  overlayKey,
  pressesLetter,
  type OverlayKey,
} from './selection/keyboard';
import { stageGeometry } from './selection/placement';
import {
  clearSel,
  hitTest,
  initialSel,
  selDown,
  selMove,
  selUp,
  type Handle,
  type Hit,
  type SelState,
} from './selection/selection-machine';

export interface OverlayBridge {
  painted(captureId: number, monitorId: number): Promise<void>;
  cancel(captureId: number): Promise<void>;
  finish(meta: FinishMetaView, rgba: Uint8Array, exportMs: number): Promise<FinishOutcomeView>;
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

export interface OverlayView {
  capture: OverlayCapture | null;
  snapshot: EngineSnapshot;
  selection: SelState;
  pointer: Pt | null;
  error: GlintError | null;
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
    style: { color: PALETTE.gold, stroke: 'medium', fontSizePt: 18, mosaicIntensity: 6 },
    canUndo: false,
    canRedo: false,
    shapeCount: 0,
    editingText: null,
  },
  selection: initialSel,
  pointer: null,
  error: null,
};

interface Run {
  readonly event: CaptureBeginEvent;
  readonly bounds: Box;
  readonly engine: AnnotationEngine;
  readonly stage: Konva.Stage;
  readonly renderer: KonvaRenderer;
  readonly text: TextEditorOverlay;
  readonly layers: readonly HTMLElement[];
  textArea: HTMLTextAreaElement | null;
  frame: LoadedFrame | null;
  drag: 'none' | 'select' | 'draw';
  ownsSelection: boolean;
  finish: 'open' | 'exporting' | 'sent';
  cancelling: boolean;
  remembered: ToolStateView;
}

const HANDLE_TARGET_CSS_PX = 36;
const REACH_WHILE_DRAWING_CSS_PX = 9;

const handleCursors: Readonly<Record<Handle, string>> = {
  nw: 'nwse-resize',
  se: 'nwse-resize',
  ne: 'nesw-resize',
  sw: 'nesw-resize',
  n: 'ns-resize',
  s: 'ns-resize',
  e: 'ew-resize',
  w: 'ew-resize',
};

function cursorFor(hit: Hit, tool: ToolId | null): string {
  if (hit.kind === 'handle') return handleCursors[hit.handle];
  return hit.kind === 'inside' && !tool ? 'move' : 'crosshair';
}

function modifiers(input: PointerInput): Modifiers {
  return {
    shift: input.shiftKey,
    alt: input.altKey,
    meta: input.metaKey,
    ctrl: input.ctrlKey,
  };
}

export function isTextField(target: EventTarget | null): boolean {
  return target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
}

function activatesButton(event: KeyboardEvent): boolean {
  return (
    (event.key === 'Enter' || event.key === ' ') &&
    event.target instanceof Element &&
    event.target.closest('button') !== null
  );
}

function sameSnapshot(a: EngineSnapshot, b: EngineSnapshot): boolean {
  return (
    a.tool === b.tool &&
    a.style.color === b.style.color &&
    a.style.stroke === b.style.stroke &&
    a.canUndo === b.canUndo &&
    a.canRedo === b.canRedo &&
    a.shapeCount === b.shapeCount &&
    a.editingText?.x === b.editingText?.x &&
    a.editingText?.y === b.editingText?.y
  );
}

function sameToolState(a: ToolStateView, b: ToolStateView): boolean {
  return a.tool === b.tool && a.color === b.color && a.stroke === b.stroke;
}

function twoAnimationFrames(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
  });
}

function offscreenStage(width: number, height: number): Konva.Stage {
  return new Konva.Stage({ container: document.createElement('div'), width, height });
}

function fillLayer(root: HTMLElement): HTMLElement {
  const layer = document.createElement('div');
  Object.assign(layer.style, { position: 'absolute', inset: '0' });
  root.appendChild(layer);
  return layer;
}

export class OverlaySession {
  readonly root: HTMLElement;
  private readonly bridge: OverlayBridge;
  private readonly textLabel: () => string;
  private readonly listeners = new Set<(view: OverlayView) => void>();
  private current: OverlayView = idleView;
  private run: Run | null = null;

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

  selectionClaimed(event: SelectionClaimedEvent): void {
    const run = this.run;
    if (!run || run.event.captureId !== event.captureId) return;
    if (run.event.monitor.id === event.monitorId) return;
    run.ownsSelection = false;
    run.drag = 'none';
    run.engine.cancelText();
    this.setSelection(clearSel());
  }

  end(): void {
    const run = this.run;
    if (!run) return;
    this.run = null;
    run.engine.dispose();
    run.text.close();
    run.renderer.destroy();
    run.stage.destroy();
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
          retina2x: run.event.tools.saveRetina2x,
        },
        offscreenStage,
      );
    } catch (error) {
      run.finish = 'open';
      this.showError(run, error);
      return;
    }
    const exportMs = performance.now() - started;
    if (this.run !== run) return;
    run.finish = 'sent';
    try {
      const { data, width, height } = exported;
      const { captureId, monitor } = run.event;
      await this.bridge.finish(
        { capture: captureId, monitor: monitor.id, width, height, action, rect, source: 'area' },
        data,
        exportMs,
      );
      if (this.run === run) this.end();
    } catch (error) {
      this.showError(run, error);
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
    }
  }

  pointerDown(input: PointerInput): void {
    const run = this.interactive();
    if (!run) return;
    const p = this.toImage(run, input);
    const { selection } = this.current;
    const hit = this.hit(run, p);
    if (this.activeTool() && hit.kind !== 'handle') {
      run.drag = 'draw';
      run.engine.pointerDown(p, modifiers(input));
      return;
    }
    run.drag = 'select';
    if (hit.kind === 'outside') void this.claimSelection();
    this.update({ selection: selDown(selection, p, hit), pointer: p });
  }

  pointerMove(input: PointerInput): void {
    const run = this.interactive();
    if (!run) return;
    const p = this.toImage(run, input);
    if (run.drag === 'draw') {
      run.engine.pointerMove(p, modifiers(input));
    } else if (run.drag === 'select') {
      const selection = selMove(this.current.selection, p, modifiers(input), run.bounds);
      this.update({ selection, pointer: p });
    } else {
      this.root.style.cursor = cursorFor(this.hit(run, p), this.activeTool());
    }
  }

  pointerUp(input: PointerInput): void {
    const run = this.interactive();
    if (!run) return;
    const p = this.toImage(run, input);
    const { drag } = run;
    run.drag = 'none';
    if (drag === 'draw') {
      run.engine.pointerUp(p, modifiers(input));
    } else if (drag === 'select') {
      const released = selUp(this.current.selection, p, modifiers(input), run.bounds);
      this.setSelection(released.state);
      if (released.cancelled) void this.cancel();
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
      const { start } = this.current.selection;
      this.setSelection(start ? { ...initialSel, phase: 'selected', rect: start } : clearSel());
    }
  }

  keyDown(event: KeyboardEvent): void {
    const run = this.run;
    if (!run || run.finish === 'exporting' || event.isComposing) return;
    const { platform, tools, monitor } = run.event;
    const textFocused = isTextField(event.target);
    if (!textFocused && hasPrimaryModifier(event, platform) && pressesLetter(event, 'A')) {
      event.preventDefault();
      return;
    }
    if (activatesButton(event)) return;
    const action = overlayKey(event, {
      rect: this.current.selection.rect,
      bounds: run.bounds,
      tool: this.activeTool(),
      textFocused,
      toolKeys: tools.toolKeys,
      platform,
      scale: monitor.scale,
    });
    if (action.kind === 'none') return;
    event.preventDefault();
    this.perform(run, action);
  }

  toggleTool(tool: ToolId): void {
    const engine = this.interactive()?.engine;
    engine?.setTool(engine.snapshot.tool === tool ? null : tool);
  }

  setColor(hex: string): void {
    this.interactive()?.engine.setColor(hex);
  }

  setStroke(stroke: StrokeLevel): void {
    this.interactive()?.engine.setStroke(stroke);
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
    const layer = new Konva.Layer({
      listening: false,
      scaleX: geometry.contentScale,
      scaleY: geometry.contentScale,
    });
    layer.getCanvas().setPixelRatio(geometry.pixelRatio);
    stage.add(layer);
    const bounds = { x: 0, y: 0, width: frame.width, height: frame.height };
    const { tool, color, stroke, fontSizePt, mosaicIntensity } = tools;
    const engine = new AnnotationEngine({
      scale: monitor.scale,
      bounds,
      tool,
      style: { color, stroke, fontSizePt, mosaicIntensity },
    });
    const text = new TextEditorOverlay(textHost);
    const run: Run = {
      event,
      bounds,
      engine,
      stage,
      renderer: new KonvaRenderer(layer, { scale: monitor.scale }),
      text,
      layers: [container, textHost],
      textArea: null,
      frame: null,
      drag: 'none',
      ownsSelection: false,
      finish: 'open',
      cancelling: false,
      remembered: { tool, color, stroke },
    };
    engine.setTextFlush(() => text.commit());
    engine.subscribe((snapshot, doc, preview) => this.onEngine(run, snapshot, doc, preview));
    this.root.style.cursor = 'crosshair';
    this.update({ ...idleView, snapshot: engine.snapshot });
    return run;
  }

  private onEngine(
    run: Run,
    snapshot: EngineSnapshot,
    doc: AnnotationDoc,
    preview: ShapeDraft | null,
  ): void {
    run.renderer.render(doc, preview);
    this.syncTextEditor(run, snapshot);
    if (sameSnapshot(snapshot, this.current.snapshot)) return;
    this.update({ snapshot });
    this.rememberTool(run, snapshot);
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
      onCommit: (value) => run.engine.commitText(value),
      onCancel: () => run.engine.cancelText(),
    });
    area.setAttribute('aria-label', this.textLabel());
    area.style.pointerEvents = 'auto';
    run.textArea = area;
  }

  private rememberTool(run: Run, snapshot: EngineSnapshot): void {
    if (!run.event.tools.rememberLastTool) return;
    const state: ToolStateView = {
      tool: snapshot.tool ?? run.remembered.tool,
      color: snapshot.style.color,
      stroke: snapshot.style.stroke,
    };
    if (sameToolState(state, run.remembered)) return;
    run.remembered = state;
    this.bridge.rememberTool(state).catch((error: unknown) => {
      this.bridge.report(toGlintError(error));
    });
  }

  private perform(run: Run, action: OverlayKey): void {
    if (action.kind === 'close') {
      void this.cancel();
    } else if (action.kind === 'clear-selection') {
      run.drag = 'none';
      this.setSelection(clearSel());
    } else if (action.kind === 'deselect-tool') {
      run.drag = 'none';
      run.engine.setTool(null);
    } else if (run.drag !== 'none' || !run.frame) {
      return;
    } else if (action.kind === 'rect') {
      this.setSelection({ ...initialSel, phase: 'selected', rect: action.rect });
    } else if (action.kind === 'confirm') {
      void this.finish('done');
    } else if (action.kind === 'copy') {
      void this.finish('copy');
    } else if (action.kind === 'undo') {
      run.engine.undo();
    } else if (action.kind === 'redo') {
      run.engine.redo();
    } else if (action.kind === 'tool') {
      run.engine.setTool(action.tool);
    }
  }

  private interactive(): Run | null {
    return this.run?.frame && this.run.finish !== 'exporting' ? this.run : null;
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

  private toImage(run: Run, input: PointerInput): Pt {
    const { scale } = run.event.monitor;
    return clampPt(
      { x: Math.round(input.clientX * scale), y: Math.round(input.clientY * scale) },
      run.bounds,
    );
  }

  private setSelection(selection: SelState): void {
    this.update({ selection, pointer: null });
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
    onEvent('capture:end', (event) => session.captureEnded(event)),
    onEvent('overlay:selection-claimed', (event) => session.selectionClaimed(event)),
  ]);
  return () => {
    for (const stop of stops) stop();
  };
}
