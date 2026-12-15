export type ToolId =
  | 'rect'
  | 'ellipse'
  | 'line'
  | 'arrow'
  | 'pen'
  | 'highlighter'
  | 'mosaic'
  | 'text'
  | 'step'
  | 'select'
  | 'image'
  | 'crop';
export interface Pt {
  x: number;
  y: number;
}
export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}
export interface Modifiers {
  shift: boolean;
  alt: boolean;
  meta: boolean;
  ctrl: boolean;
}
export type MosaicMode = 'pixelate' | 'blur' | 'solid';
export type ArrowStyle = 'straight' | 'curved' | 'double';
export interface MosaicLayer {
  readonly box: Box;
  readonly block: number;
  readonly mode: MosaicMode;
  readonly color: string | null;
}
export type ShapeId = number;
export type AssetId = number;
export type Shape =
  | { id: ShapeId; kind: 'rect'; box: Box; color: string; strokeWidth: number }
  | { id: ShapeId; kind: 'ellipse'; box: Box; color: string; strokeWidth: number }
  | { id: ShapeId; kind: 'line'; a: Pt; b: Pt; color: string; strokeWidth: number }
  | {
      id: ShapeId;
      kind: 'arrow';
      a: Pt;
      b: Pt;
      color: string;
      strokeWidth: number;
      headSize: number;
      style?: ArrowStyle;
      bend?: number;
    }
  | { id: ShapeId; kind: 'pen'; points: readonly number[]; color: string; strokeWidth: number }
  | {
      id: ShapeId;
      kind: 'highlighter';
      points: readonly number[];
      color: string;
      strokeWidth: number;
    }
  | { id: ShapeId; kind: 'mosaic'; box: Box; block: number; mode?: MosaicMode; color?: string }
  | { id: ShapeId; kind: 'text'; at: Pt; text: string; color: string; fontPx: number }
  | { id: ShapeId; kind: 'step'; center: Pt; color: string; radius: number }
  | { id: ShapeId; kind: 'image'; box: Box; asset: AssetId };
export type StrokedShape = Extract<Shape, { strokeWidth: number }>;
export type DistributiveOmit<T, K extends PropertyKey> = T extends unknown ? Omit<T, K> : never;
export type ShapeDraft = DistributiveOmit<Shape, 'id'>;
export type ShapePreview = ShapeDraft | Shape;
export interface ToolStyle {
  color: string;
  stroke: number;
  fontSizePt: number;
  mosaicIntensity: number;
  mosaicMode?: MosaicMode;
  arrowStyle?: ArrowStyle;
}
export interface FramePixels {
  data: Uint8ClampedArray;
  width: number;
  height: number;
}
