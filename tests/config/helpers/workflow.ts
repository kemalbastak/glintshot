import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const workflows = resolve(import.meta.dirname, '..', '..', '..', '.github', 'workflows');

export type Yaml = string | boolean | Yaml[] | { [key: string]: Yaml };
interface Line {
  indent: number;
  text: string;
}

const keyLine = /^([A-Za-z0-9_.-]+):(?:\s+(.*))?$/;

function scalar(text: string): Yaml {
  const value = text.trim();
  if (value === 'true') return true;
  if (value === 'false') return false;
  if (value.startsWith('[') && value.endsWith(']')) {
    return value
      .slice(1, -1)
      .split(',')
      .map((part) => scalar(part))
      .filter((part) => part !== '');
  }
  const quoted = /^(['"])(.*)\1$/.exec(value);
  return quoted ? (quoted[2] as string) : value;
}

export function parseYaml(text: string): Yaml {
  if (text.includes('\t')) throw new Error('tab in workflow');
  const lines: Line[] = text
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => ({ indent: line.length - line.trimStart().length, text: line.trim() }));
  let at = 0;

  function block(indent: number): Yaml {
    const first = lines[at] as Line;
    return first.text.startsWith('- ') ? sequence(indent) : mapping(indent);
  }

  function sequence(indent: number): Yaml {
    const items: Yaml[] = [];
    while (at < lines.length && (lines[at] as Line).indent === indent) {
      const line = lines[at] as Line;
      if (!line.text.startsWith('- ')) break;
      const rest = line.text.slice(2);
      if (keyLine.test(rest)) {
        lines[at] = { indent: indent + 2, text: rest };
        items.push(mapping(indent + 2));
      } else {
        at += 1;
        items.push(scalar(rest));
      }
    }
    return items;
  }

  function mapping(indent: number): Yaml {
    const map: { [key: string]: Yaml } = {};
    while (at < lines.length && (lines[at] as Line).indent === indent) {
      const line = lines[at] as Line;
      const match = keyLine.exec(line.text);
      if (!match) throw new Error(`not a mapping line: ${line.text}`);
      const key = match[1] as string;
      if (key in map) throw new Error(`duplicate key: ${key}`);
      const value = match[2];
      at += 1;
      if (value === '|') {
        const body: string[] = [];
        while (at < lines.length && (lines[at] as Line).indent > indent) {
          body.push((lines[at] as Line).text);
          at += 1;
        }
        map[key] = body.join('\n');
      } else if (value === undefined) {
        const next = lines[at];
        map[key] = next && next.indent > indent ? block(next.indent) : '';
      } else {
        map[key] = scalar(value);
      }
    }
    return map;
  }

  const parsed = block(0);
  if (at !== lines.length) throw new Error(`unparsed line: ${(lines[at] as Line).text}`);
  return parsed;
}

export interface Step {
  id?: string;
  if?: string;
  'continue-on-error'?: boolean;
  name?: string;
  uses?: string;
  run?: string;
  with?: Record<string, string | boolean>;
  env?: Record<string, string>;
  shell?: string;
}
export interface Job {
  'runs-on': string;
  needs?: string | string[];
  if?: string;
  environment?: string;
  outputs?: Record<string, string>;
  env?: Record<string, string>;
  'continue-on-error'?: boolean;
  'timeout-minutes'?: string;
  permissions?: Record<string, string>;
  steps: Step[];
}
export interface Workflow {
  name: string;
  on: Record<string, unknown>;
  permissions: Record<string, string>;
  concurrency: string | Record<string, string | boolean>;
  env: Record<string, string>;
  jobs: Record<string, Job>;
}

export const workflowSource = (name: string): string =>
  readFileSync(resolve(workflows, name), 'utf8');

export const parseWorkflow = (text: string): Workflow => parseYaml(text) as unknown as Workflow;

export const runs = (job: Job | undefined): string[] =>
  (job?.steps ?? []).flatMap((step) => (step.run === undefined ? [] : [step.run.trim()]));

export const uses = (job: Job | undefined): string[] =>
  (job?.steps ?? []).flatMap((step) => (step.uses === undefined ? [] : [step.uses]));
