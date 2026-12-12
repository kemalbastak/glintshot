import type { ToolId } from '../annotation';

export type ToolbarTool = Exclude<ToolId, 'crop'>;

export interface ToolItem {
  readonly tool: ToolbarTool;
  readonly pressed: boolean | undefined;
}

export function toolItems(tools: readonly ToolbarTool[], active: ToolId | null): ToolItem[] {
  return tools.map((tool) => ({
    tool,
    pressed: tool === 'image' ? undefined : tool === active,
  }));
}
