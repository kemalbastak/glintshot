import type { ToolId } from '../annotation';

export interface ToolItem<T extends ToolId = ToolId> {
  readonly tool: T;
  readonly pressed: boolean | undefined;
}

export function toolItems<T extends ToolId>(
  tools: readonly T[],
  active: ToolId | null,
): ToolItem<T>[] {
  return tools.map((tool) => ({
    tool,
    pressed: tool === 'image' ? undefined : tool === active,
  }));
}
