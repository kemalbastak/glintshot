import Konva from 'konva';
import { arrowShaft, arrowStyleOf } from '../arrow';
import {
  ANNOTATION_FONT_FAMILY,
  HIGHLIGHTER,
  MOSAIC_PREVIEW_COLOR,
  PEN_TENSION,
  STEP_TEXT_COLOR,
  TEXT_LINE_HEIGHT,
} from '../style';
import type { Box, ShapeDraft } from '../types';

export type NodeSpec =
  | { type: 'rect'; config: Konva.RectConfig }
  | { type: 'ellipse'; config: Konva.EllipseConfig }
  | { type: 'line'; config: Konva.LineConfig }
  | { type: 'arrow'; config: Konva.ArrowConfig }
  | { type: 'text'; config: Konva.TextConfig }
  | { type: 'step'; group: Konva.GroupConfig; circle: Konva.CircleConfig; label: Konva.TextConfig };

const base = { listening: false } as const;
const round = { lineCap: 'round', lineJoin: 'round' } as const;

export function imageConfig(box: Box, image: CanvasImageSource): Konva.ImageConfig {
  return { ...base, ...box, image, perfectDrawEnabled: false };
}

function textConfig(text: string, fontPx: number): Konva.TextConfig {
  return {
    ...base,
    text,
    fontSize: fontPx,
    fontFamily: ANNOTATION_FONT_FAMILY,
    fontStyle: 'bold',
    lineHeight: TEXT_LINE_HEIGHT,
  };
}

export function measureText(text: string, fontPx: number): { width: number; height: number } {
  const node = new Konva.Text(textConfig(text, fontPx));
  const size = node.size();
  node.destroy();
  return size;
}

export function nodeSpec(
  draft: ShapeDraft,
  stepNumber: number | undefined,
  scale: number,
): NodeSpec {
  switch (draft.kind) {
    case 'rect':
      return {
        type: 'rect',
        config: { ...base, ...draft.box, stroke: draft.color, strokeWidth: draft.strokeWidth },
      };
    case 'ellipse':
      return {
        type: 'ellipse',
        config: {
          ...base,
          x: draft.box.x + draft.box.width / 2,
          y: draft.box.y + draft.box.height / 2,
          radiusX: draft.box.width / 2,
          radiusY: draft.box.height / 2,
          stroke: draft.color,
          strokeWidth: draft.strokeWidth,
        },
      };
    case 'line':
      return {
        type: 'line',
        config: {
          ...base,
          ...round,
          points: [draft.a.x, draft.a.y, draft.b.x, draft.b.y],
          stroke: draft.color,
          strokeWidth: draft.strokeWidth,
        },
      };
    case 'arrow':
      return {
        type: 'arrow',
        config: {
          ...base,
          ...round,
          points: arrowShaft(draft) as number[],
          bezier: arrowStyleOf(draft) === 'curved',
          pointerAtBeginning: arrowStyleOf(draft) === 'double',
          stroke: draft.color,
          fill: draft.color,
          strokeWidth: draft.strokeWidth,
          pointerLength: draft.headSize,
          pointerWidth: draft.headSize,
        },
      };
    case 'pen':
      return {
        type: 'line',
        config: {
          ...base,
          ...round,
          points: draft.points as number[],
          stroke: draft.color,
          strokeWidth: draft.strokeWidth,
          tension: PEN_TENSION,
        },
      };
    case 'highlighter':
      return {
        type: 'line',
        config: {
          ...base,
          ...round,
          points: draft.points as number[],
          stroke: draft.color,
          strokeWidth: draft.strokeWidth,
          opacity: HIGHLIGHTER.alpha,
          globalCompositeOperation: HIGHLIGHTER.blend,
        },
      };
    case 'mosaic':
    case 'image':
      return {
        type: 'rect',
        config: {
          ...base,
          ...draft.box,
          stroke: MOSAIC_PREVIEW_COLOR,
          strokeWidth: scale,
          dash: [4 * scale, 4 * scale],
        },
      };
    case 'text':
      return {
        type: 'text',
        config: {
          ...textConfig(draft.text, draft.fontPx),
          x: draft.at.x,
          y: draft.at.y,
          fill: draft.color,
        },
      };
    case 'step':
      return {
        type: 'step',
        group: { ...base, x: draft.center.x, y: draft.center.y },
        circle: { ...base, radius: draft.radius, fill: draft.color },
        label: {
          ...base,
          x: -draft.radius,
          y: -draft.radius,
          width: 2 * draft.radius,
          height: 2 * draft.radius,
          text: String(stepNumber ?? ''),
          fontSize: draft.radius,
          fontFamily: ANNOTATION_FONT_FAMILY,
          fontStyle: 'bold',
          align: 'center',
          verticalAlign: 'middle',
          fill: STEP_TEXT_COLOR,
        },
      };
  }
}

export function updateNode(node: Konva.Shape | Konva.Group, spec: NodeSpec): void {
  if (spec.type !== 'step') {
    node.setAttrs(spec.config);
    return;
  }
  node.setAttrs(spec.group);
  const [circle, label] = (node as Konva.Group).getChildren();
  circle?.setAttrs(spec.circle);
  label?.setAttrs(spec.label);
}

export function createNode(spec: NodeSpec): Konva.Shape | Konva.Group {
  switch (spec.type) {
    case 'rect':
      return new Konva.Rect(spec.config);
    case 'ellipse':
      return new Konva.Ellipse(spec.config);
    case 'line':
      return new Konva.Line(spec.config);
    case 'arrow':
      return new Konva.Arrow(spec.config);
    case 'text':
      return new Konva.Text(spec.config);
    case 'step': {
      const group = new Konva.Group(spec.group);
      group.add(new Konva.Circle(spec.circle), new Konva.Text(spec.label));
      return group;
    }
  }
}
