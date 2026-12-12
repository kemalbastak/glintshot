import Konva from 'konva';
import {
  ANNOTATION_FONT_FAMILY,
  HIGHLIGHTER,
  MOSAIC_PREVIEW_COLOR,
  STEP_TEXT_COLOR,
  TEXT_LINE_HEIGHT,
} from '../style';
import type { ShapeDraft } from '../types';

export type NodeSpec =
  | { type: 'rect'; config: Konva.RectConfig }
  | { type: 'ellipse'; config: Konva.EllipseConfig }
  | { type: 'line'; config: Konva.LineConfig }
  | { type: 'arrow'; config: Konva.ArrowConfig }
  | { type: 'text'; config: Konva.TextConfig }
  | { type: 'step'; group: Konva.GroupConfig; circle: Konva.CircleConfig; label: Konva.TextConfig };

const base = { listening: false } as const;
const round = { lineCap: 'round', lineJoin: 'round' } as const;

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
          points: [draft.a.x, draft.a.y, draft.b.x, draft.b.y],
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
          tension: 0.5,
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
          ...base,
          x: draft.at.x,
          y: draft.at.y,
          text: draft.text,
          fontSize: draft.fontPx,
          fontFamily: ANNOTATION_FONT_FAMILY,
          fontStyle: 'bold',
          lineHeight: TEXT_LINE_HEIGHT,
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
