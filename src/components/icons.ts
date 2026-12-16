export interface IconShape {
  readonly tag: 'path' | 'rect' | 'circle' | 'ellipse';
  readonly attrs: Readonly<Record<string, string>>;
}

const path = (d: string, extra: Record<string, string> = {}): IconShape => ({
  tag: 'path',
  attrs: { d, ...extra },
});
const rect = (
  x: number,
  y: number,
  width: number,
  height: number,
  extra: Record<string, string> = {},
): IconShape => ({
  tag: 'rect',
  attrs: { x: String(x), y: String(y), width: String(width), height: String(height), ...extra },
});
const circle = (cx: number, cy: number, r: number): IconShape => ({
  tag: 'circle',
  attrs: { cx: String(cx), cy: String(cy), r: String(r) },
});
const docked = (edge: string): readonly IconShape[] => [
  rect(3, 4, 18, 16, { rx: '2' }),
  path(edge, { 'stroke-width': '2.8' }),
];

export const icons = {
  cancel: [circle(12, 12, 9), path('M9 9l6 6M15 9l-6 6')],
  select: [path('M5 3l14 8-6 2-2 6z')],
  rect: [rect(4, 5, 16, 14, { rx: '1.5' })],
  ellipse: [{ tag: 'ellipse', attrs: { cx: '12', cy: '12', rx: '9', ry: '6' } }],
  line: [path('M5 19L19 5')],
  arrow: [path('M5 19L19 5M9 5h10v10')],
  arrowStraight: [path('M4 12h16M15 7l5 5-5 5')],
  arrowCurved: [path('M4 18C6 9 12 6 20 9M17 4l3 5-5.5 2')],
  arrowDouble: [path('M3 12h18M8 7l-5 5 5 5M16 7l5 5-5 5')],
  pen: [path('M4 20l4-1 11-11-3-3L5 16z')],
  highlighter: [path('M3 21h8M14 4l6 6-9 9H5v-6z')],
  mosaic: [
    rect(4, 4, 16, 16, { rx: '2' }),
    path('M12 4v16M4 12h16', { 'stroke-width': '1' }),
    rect(12, 4, 8, 8, { fill: 'currentColor' }),
    rect(4, 12, 8, 8, { fill: 'currentColor' }),
  ],
  text: [path('M5 6V4h14v2M12 4v16M9 20h6')],
  step: [circle(12, 12, 8), path('M11 9l2-1v8')],
  image: [
    rect(3, 5, 15, 14, { rx: '2' }),
    circle(8, 10, 1.5),
    path('M3 17l5-4 4 3 3-2 3 3M20 3v6M17 6h6'),
  ],
  crop: [path('M6 2v14a2 2 0 0 0 2 2h14M2 6h14a2 2 0 0 1 2 2v14')],
  zoomIn: [circle(11, 11, 7), path('M21 21l-5-5M11 8v6M8 11h6')],
  zoomOut: [circle(11, 11, 7), path('M21 21l-5-5M8 11h6')],
  zoomFit: [
    path('M4 9V5a1 1 0 0 1 1-1h4M20 9V5a1 1 0 0 0-1-1h-4M4 15v4a1 1 0 0 0 1 1h4'),
    path('M20 15v4a1 1 0 0 1-1 1h-4'),
    rect(8, 9, 8, 6, { rx: '1' }),
  ],
  undo: [path('M9 14L4 9l5-5'), path('M4 9h10a6 6 0 0 1 0 12h-3')],
  redo: [path('M15 14l5-5-5-5'), path('M20 9H10a6 6 0 0 0 0 12h3')],
  ocr: [
    path(
      'M4 8V5a1 1 0 0 1 1-1h3M16 4h3a1 1 0 0 1 1 1v3M20 16v3a1 1 0 0 1-1 1h-3M8 20H5a1 1 0 0 1-1-1v-3M9 16l3-8 3 8M10 13.5h4',
    ),
  ],
  pin: [path('M15 4l5 5-3 1-4 4 1 4-2 1-4-4-4 4M8 11l5-5 1-3')],
  save: [path('M12 4v11M7 10l5 5 5-5M5 20h14')],
  copy: [
    rect(8, 8, 12, 12, { rx: '2' }),
    path('M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3'),
  ],
  plus: [path('M12 5v14M5 12h14')],
  more: [5, 12, 19].map((x) => circle(x, 12, 1)),
  close: [path('M6 6l12 12M18 6L6 18')],
  check: [path('M5 12l5 5 9-10')],
  chevronDown: [path('M6 9l6 6 6-6')],
  warning: [path('M12 4L2.5 20h19z'), path('M12 10v4.5M12 17.2v.1')],
  logo: [
    path('M12 2 L14 10 L22 12 L14 14 L12 22 L10 14 L2 12 L10 10 Z', {
      fill: 'currentColor',
      stroke: 'none',
    }),
  ],
  captureArea: [
    path(
      'M4 8V5a1 1 0 0 1 1-1h3M16 4h3a1 1 0 0 1 1 1v3M20 16v3a1 1 0 0 1-1 1h-3M8 20H5a1 1 0 0 1-1-1v-3',
    ),
  ],
  captureFull: [rect(2, 4, 20, 13, { rx: '2' }), path('M8 21h8M12 17v4')],
  recaptureLast: [path('M4 12a8 8 0 1 0 3-6.2'), path('M4 4v4h4')],
  clipboardHistory: [rect(6, 4, 12, 17, { rx: '2' }), path('M9 4V3h6v1M9 10h6M9 14h4')],
  settings: [
    circle(12, 12, 3),
    path(
      'M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z',
    ),
  ],
  search: [circle(11, 11, 7), path('M21 21l-5-5')],
  pause: [path('M9 5v14M15 5v14')],
  trash: [path('M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5')],
  link: [
    path('M10 14a4 4 0 0 0 6 0l3-3a4 4 0 0 0-6-6l-1 1M14 10a4 4 0 0 0-6 0l-3 3a4 4 0 0 0 6 6l1-1'),
  ],
  lock: [rect(5, 11, 14, 9, { rx: '2' }), path('M8 11V8a4 4 0 0 1 8 0v3')],
  file: [path('M6 3h8l5 5v12a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z'), path('M14 3v5h5')],
  shield: [path('M12 3l8 3v6c0 4.5-3.4 8-8 9-4.6-1-8-4.5-8-9V6z')],
  dockBottom: docked('M3 16h18'),
  dockTop: docked('M3 8h18'),
  dockLeft: docked('M8 4v16'),
  dockRight: docked('M16 4v16'),
  quit: [path('M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4M16 17l5-5-5-5M21 12H9')],
} satisfies Record<string, readonly IconShape[]>;

export type IconName = keyof typeof icons;
