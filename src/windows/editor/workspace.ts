import Konva from 'konva';
import {
  AnnotationEngine,
  AssetStore,
  ChromeRenderer,
  HIT_TOLERANCE_CSS_PX,
  KonvaRenderer,
  TextEditorOverlay,
  clampPt,
  containsPt,
  exportSelection,
  intersect,
  textFontPx,
  toImage,
  toScreen,
  type AnnotationDoc,
  type Box,
  type EngineSnapshot,
  type ExportedBitmap,
  type Modifiers,
  type Pt,
  type ShapePreview,
  type ToolId,
  type ViewSize,
  type Viewport,
} from '../../annotation';
import type { LoadedFrame } from '../../annotation-ui/frame-loader';
import { fillLayer, offscreenStage } from '../../annotation-ui/host';
import { modifiers } from '../../annotation-ui/keys';
import { stageGeometry, type StageGeometry } from '../../annotation-ui/placement';
import { wheelPan, wheelZoomFactor, type WheelLike } from '../../annotation-ui/wheel';
import type { EditorView } from '../../ipc/types';
import { CropRect } from './crop-rect';
import { EditorViewport } from './editor-viewport';

export interface CanvasSize extends ViewSize {
  pixelRatio: number;
}

export interface CanvasPointer extends Pt {
  button: number;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  ctrlKey: boolean;
}

export interface ShownCrop {
  readonly box: Box;
  readonly tooSmall: boolean;
}

export interface WorkspaceOptions {
  root: HTMLElement;
  view: EditorView;
  frame: LoadedFrame;
  size: CanvasSize;
  textLabel: () => string;
  onChange: () => void;
}

type Gesture = { kind: 'none' | 'draw' | 'crop' } | { kind: 'pan'; at: Pt };

const IDLE: Gesture = Object.freeze({ kind: 'none' });
const MIDDLE_BUTTON = 1;

function geometryOf({ width, height, pixelRatio }: CanvasSize): StageGeometry {
  return stageGeometry({ logicalWidth: width, logicalHeight: height, scale: pixelRatio });
}

function addLayer(stage: Konva.Stage, pixelRatio: number): Konva.Layer {
  const layer = new Konva.Layer({ listening: false });
  layer.getCanvas().setPixelRatio(pixelRatio);
  stage.add(layer);
  return layer;
}

export class EditorWorkspace {
  readonly assets = new AssetStore();
  readonly engine: AnnotationEngine;
  retina2x: boolean;
  private readonly root: HTMLElement;
  private readonly view: EditorView;
  private readonly frame: LoadedFrame;
  private readonly textLabel: () => string;
  private readonly onChange: () => void;
  private readonly stage: Konva.Stage;
  private readonly hosts: readonly HTMLElement[];
  private readonly renderer: KonvaRenderer;
  private readonly chrome: ChromeRenderer;
  private readonly text: TextEditorOverlay;
  private readonly viewport: EditorViewport;
  private size: CanvasSize;
  private textArea: HTMLTextAreaElement | null = null;
  private region: Box | null = null;
  private cropRect: CropRect | null = null;
  private shownCrop: ShownCrop | null = null;
  private toolBeforeCrop: ToolId;
  private gesture: Gesture = IDLE;
  private pansByKey = false;
  private scheduled: number | null = null;

  constructor({ root, view, frame, size, textLabel, onChange }: WorkspaceOptions) {
    this.root = root;
    this.view = view;
    this.frame = frame;
    this.size = size;
    this.textLabel = textLabel;
    this.onChange = onChange;
    const { scale } = view;
    const { color, stroke, fontSizePt, mosaicIntensity, mosaicMode, arrowStyle } = view.tools;
    this.retina2x = view.tools.saveRetina2x;
    this.toolBeforeCrop = view.tools.tool ?? 'select';
    this.engine = new AnnotationEngine({
      scale,
      bounds: { x: 0, y: 0, width: view.width, height: view.height },
      tool: this.toolBeforeCrop,
      style: { color, stroke, fontSizePt, mosaicIntensity, mosaicMode, arrowStyle },
      assets: this.assets,
    });
    const container = fillLayer(root);
    const textHost = fillLayer(root);
    textHost.style.pointerEvents = 'none';
    this.hosts = [container, textHost];
    const { cssWidth, cssHeight, pixelRatio } = geometryOf(size);
    this.stage = new Konva.Stage({
      container: container as HTMLDivElement,
      width: cssWidth,
      height: cssHeight,
      listening: false,
    });
    this.renderer = new KonvaRenderer(addLayer(this.stage, pixelRatio), {
      scale,
      assets: this.assets,
    });
    this.chrome = new ChromeRenderer(addLayer(this.stage, pixelRatio), { scale });
    this.text = new TextEditorOverlay(textHost);
    this.viewport = new EditorViewport(view, size);
    this.renderer.setFrame(frame.source, frame.pixels);
    this.renderer.render(this.engine.doc, null);
    this.showView();
    this.engine.setTextFlush(() => this.text.commit());
    this.engine.subscribe((snapshot, doc, preview) => this.onEngine(snapshot, doc, preview));
    this.showCursor(null);
  }

  get bounds(): Box {
    return this.engine.bounds;
  }

  get zoom(): number {
    return this.viewport.current.zoom;
  }

  get crop(): ShownCrop | null {
    return this.shownCrop;
  }

  get busy(): boolean {
    return this.gesture.kind !== 'none' || this.cropRect !== null;
  }

  get visibleArea(): Box {
    const { bounds } = this;
    const { x, y } = toImage(this.viewport.current, { x: 0, y: 0 });
    const { width, height } = this.size;
    return (
      intersect({ x, y, width: width / this.zoom, height: height / this.zoom }, bounds) ?? bounds
    );
  }

  dispose(): void {
    if (this.scheduled !== null) cancelAnimationFrame(this.scheduled);
    this.scheduled = null;
    this.engine.dispose();
    this.text.close();
    this.renderer.destroy();
    this.chrome.destroy();
    this.stage.destroy();
    this.assets.dispose();
    this.frame.release();
    for (const host of this.hosts) host.remove();
  }

  resize(size: CanvasSize): void {
    this.size = size;
    const { cssWidth, cssHeight, pixelRatio } = geometryOf(size);
    for (const layer of this.stage.getLayers()) layer.getCanvas().setPixelRatio(pixelRatio);
    this.stage.size({ width: cssWidth, height: cssHeight });
    this.viewport.resize(size);
    this.showView();
    this.stage.draw();
  }

  exportImage(doc: AnnotationDoc): Promise<ExportedBitmap> {
    const { width, height, scale } = this.view;
    return exportSelection(
      {
        frame: this.frame.pixels,
        selection: doc.region ?? { x: 0, y: 0, width, height },
        doc,
        scale,
        retina2x: this.retina2x,
        assets: this.assets,
      },
      offscreenStage,
    );
  }

  selectTool(tool: ToolId): void {
    const current = this.engine.snapshot.tool;
    if (tool === 'crop' && current === 'crop') return;
    if (current && current !== 'crop') this.toolBeforeCrop = current;
    this.endGesture();
    this.engine.setTool(tool);
  }

  applyCrop(): void {
    const { cropRect } = this;
    if (!cropRect || cropRect.tooSmall) return;
    this.endGesture();
    this.engine.crop(cropRect.box);
    this.engine.setTool(this.toolBeforeCrop);
  }

  cancelCrop(): void {
    if (this.cropRect) this.selectTool(this.toolBeforeCrop);
  }

  clearSelection(): void {
    this.pointerCancel();
    this.engine.deselect();
  }

  zoomStep(dir: 1 | -1): void {
    this.changeZoom(() => this.viewport.step(dir));
  }

  zoomToFit(): void {
    this.changeZoom(() => this.viewport.fit());
  }

  zoomToActualSize(): void {
    this.changeZoom(() => this.viewport.actualSize());
  }

  zoomBy(factor: number, anchor: Pt): void {
    this.changeZoom(() => this.viewport.zoomBy(factor, anchor));
  }

  wheel(input: WheelLike & Pt & { zooms: boolean }): void {
    if (input.zooms) {
      this.zoomBy(wheelZoomFactor(input), input);
      return;
    }
    const { x, y } = wheelPan(input);
    this.panBy(x, y);
  }

  pointerDown(input: CanvasPointer): void {
    if (this.gesture.kind !== 'none') return;
    if (input.button === MIDDLE_BUTTON || (input.button === 0 && this.pansByKey)) {
      this.gesture = { kind: 'pan', at: { x: input.x, y: input.y } };
      this.showCursor(input);
      return;
    }
    if (input.button !== 0) return;
    const p = this.imagePoint(input);
    if (this.cropRect) {
      this.gesture = { kind: 'crop' };
      this.cropRect.down(clampPt(p, this.bounds), this.zoom);
      return;
    }
    if (this.placesAtPress() && !containsPt(this.bounds, p)) {
      this.engine.endTextEdit();
      return;
    }
    this.gesture = { kind: 'draw' };
    this.engine.pointerDown(p, modifiers(input));
  }

  pointerMove(input: CanvasPointer): void {
    const { gesture } = this;
    if (gesture.kind === 'pan') {
      this.panBy(input.x - gesture.at.x, input.y - gesture.at.y);
      this.gesture = { kind: 'pan', at: { x: input.x, y: input.y } };
    } else if (gesture.kind === 'crop') {
      this.moveCrop((crop, p, m) => crop.move(p, m), input);
    } else if (gesture.kind === 'draw') {
      this.engine.pointerMove(this.imagePoint(input), modifiers(input));
    } else {
      this.showCursor(input);
    }
  }

  pointerUp(input: CanvasPointer): void {
    const { kind } = this.gesture;
    this.gesture = IDLE;
    if (kind === 'crop') this.moveCrop((crop, p, m) => crop.up(p, m), input);
    else if (kind === 'draw') this.engine.pointerUp(this.imagePoint(input), modifiers(input));
    this.showCursor(input);
  }

  pointerCancel(): void {
    const { kind } = this.gesture;
    this.endGesture();
    if (kind === 'draw') this.engine.setTool(this.engine.snapshot.tool);
  }

  holdPanKey(held: boolean): void {
    if (this.pansByKey === held) return;
    this.pansByKey = held;
    this.showCursor(null);
  }

  private onEngine(
    snapshot: EngineSnapshot,
    doc: AnnotationDoc,
    preview: ShapePreview | null,
  ): void {
    this.renderer.render(doc, preview);
    const regionChanged = doc.region !== this.region;
    if (regionChanged) {
      this.region = doc.region;
      this.viewport.showImage(this.bounds);
      this.showView();
    }
    this.syncCrop(snapshot.tool === 'crop', regionChanged);
    this.chrome.render(doc, preview, snapshot.selected);
    this.syncTextEditor(snapshot);
    this.onChange();
  }

  private syncCrop(open: boolean, regionChanged: boolean): void {
    if (open === (this.cropRect !== null) && !(open && regionChanged)) return;
    this.cropRect = open ? new CropRect(this.bounds) : null;
    this.gesture = IDLE;
    this.showCrop();
    this.showCursor(null);
  }

  private showCrop(): void {
    const { cropRect } = this;
    this.shownCrop = cropRect && { box: cropRect.box, tooSmall: cropRect.tooSmall };
    this.chrome.renderCrop(this.shownCrop?.box ?? null, this.bounds);
  }

  private moveCrop(
    step: (crop: CropRect, p: Pt, m: Modifiers) => void,
    input: CanvasPointer,
  ): void {
    if (!this.cropRect) return;
    step(this.cropRect, clampPt(this.imagePoint(input), this.bounds), modifiers(input));
    this.showCrop();
    this.onChange();
  }

  private syncTextEditor({ editingText, style }: EngineSnapshot): void {
    if (!editingText) {
      this.text.close();
      this.textArea = null;
      return;
    }
    if (this.text.isOpen && this.textArea) {
      Object.assign(this.textArea.style, { color: style.color, caretColor: style.color });
      return;
    }
    const at = toScreen(this.viewport.current, editingText);
    const area = this.text.open({
      cssX: at.x,
      cssY: at.y,
      fontCssPx: textFontPx(style.fontSizePt, this.view.scale) * this.zoom,
      color: style.color,
      onInput: (hasText) => this.engine.textInput(hasText),
      onCommit: (value) => this.engine.commitText(value),
      onCancel: () => this.engine.cancelText(),
    });
    area.setAttribute('aria-label', this.textLabel());
    area.style.pointerEvents = 'auto';
    this.textArea = area;
  }

  private placesAtPress(): boolean {
    const { tool } = this.engine.snapshot;
    return tool === 'text' || tool === 'step';
  }

  private endGesture(): void {
    this.gesture = IDLE;
    if (!this.cropRect) return;
    this.cropRect.cancel();
    this.showCrop();
    this.onChange();
  }

  private panBy(dx: number, dy: number): void {
    this.viewport.panBy(dx, dy);
    this.scheduleView();
  }

  private changeZoom(change: () => void): void {
    this.engine.endTextEdit();
    change();
    this.scheduleView();
  }

  private scheduleView(): void {
    this.scheduled ??= requestAnimationFrame(() => {
      this.showView();
      this.onChange();
    });
  }

  private showView(): void {
    if (this.scheduled !== null) cancelAnimationFrame(this.scheduled);
    this.scheduled = null;
    const shown = this.onDevicePixels(this.viewport.current);
    this.renderer.setViewport(shown);
    this.chrome.setViewport(shown);
    this.engine.setHitTolerance(HIT_TOLERANCE_CSS_PX / shown.zoom);
    const { editingText } = this.engine.snapshot;
    if (!editingText || !this.textArea) return;
    const { x, y } = toScreen(shown, editingText);
    Object.assign(this.textArea.style, { left: `${x}px`, top: `${y}px` });
  }

  private onDevicePixels({ zoom, x, y }: Viewport): Viewport {
    const { pixelRatio } = this.size;
    const snapped = (at: number): number => Math.round(at * pixelRatio) / pixelRatio;
    return { zoom, x: snapped(x), y: snapped(y) };
  }

  private imagePoint(input: Pt): Pt {
    const { x, y } = toImage(this.viewport.current, input);
    return { x: Math.round(x), y: Math.round(y) };
  }

  private showCursor(at: Pt | null): void {
    this.root.style.cursor = this.cursorAt(at);
  }

  private cursorAt(at: Pt | null): string {
    if (this.gesture.kind === 'pan') return 'grabbing';
    if (this.pansByKey) return 'grab';
    if (this.cropRect && at) {
      return this.cropRect.cursor(clampPt(this.imagePoint(at), this.bounds), this.zoom);
    }
    return this.engine.snapshot.tool === 'select' ? 'default' : 'crosshair';
  }
}
