import type { MenuField, MenuTool } from '../menus';
import { dispatch } from '../api';

type Sources = Record<string, string>;
type Values = Record<string, string>;
export type ToolRequest = { sources: Sources; code: string; input?: { fields: Values; rows: Values[] } };
export type ToolResult = { fields: Values; message?: string; svg?: string };

declare module '../api' {
  interface Operations {
    menu_libraries: [{ packages: string[] }, Sources];
  }
}

function execute(request: ToolRequest, signal: AbortSignal): Promise<unknown> {
  return new Promise((resolve, reject) => {
    if (signal.aborted) return reject(new Error('Cancelled'));
    const worker = new Worker(new URL('./menuWorker.ts', import.meta.url), { type: 'module' });
    const close = () => {
      clearTimeout(timer);
      worker.terminate();
      signal.removeEventListener('abort', cancel);
    };
    const cancel = () => { close(); reject(new Error('Cancelled')); };
    const timer = setTimeout(() => { close(); reject(new Error('Runtime timeout')); }, 6000);
    signal.addEventListener('abort', cancel);
    worker.onerror = event => { close(); reject(new Error(event.message || 'Runtime unavailable')); };
    worker.onmessage = ({ data }) => {
      close();
      if (data.error) reject(new Error(data.error));
      else resolve(data.result);
    };
    worker.postMessage(request);
  });
}

// A validated draft can go straight into the preview without a second download or compilation.
const ready = new WeakMap<MenuTool, ToolRequest>();

export async function prepareTool(tool: MenuTool, signal: AbortSignal) {
  let request = ready.get(tool);
  if (!request) {
    const sources = await dispatch('menu_libraries', { packages: tool.packages });
    if (!sources || Object.keys(sources).length !== tool.packages.length || tool.packages.some(spec => {
      const name = spec.slice(0, spec.lastIndexOf('@'));
      return !Object.hasOwn(sources, name) || typeof sources[name] !== 'string' || !sources[name].trim();
    })) throw new Error('Incomplete library response');
    request = { sources, code: tool.code };
    await execute(request, signal);
    ready.set(tool, request);
  }
  const prepared = request;
  return (input: NonNullable<ToolRequest['input']>) => execute({ ...prepared, input }, signal);
}

export function toolResult(raw: unknown, fields: MenuField[]): ToolResult {
  const invalid = new Error('Invalid menu tool output');
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) throw invalid;
  const { message, svg, fields: patch } = raw as Partial<ToolResult>;
  if (message != null && typeof message !== 'string') throw invalid;
  if (svg != null && (typeof svg !== 'string' || !/^\s*<svg[\s>]/i.test(svg) || /[\uD800-\uDFFF]/u.test(svg))) throw invalid;
  if (patch != null && (typeof patch !== 'object' || Array.isArray(patch))) throw invalid;
  const entries = Object.entries(patch ?? {}).map(([name, value]) => {
    const field = fields.find(item => item.name === name);
    const text = String(value);
    if (!field || !['number', 'string', 'boolean'].includes(typeof value)
      || text.length > 16000 || /[\r\n]/.test(text)) throw invalid;
    if (text && ((field.type === 'select' && !field.options?.includes(text)) ||
      (field.type === 'checkbox' && !['true', 'false'].includes(text)) ||
      (field.type === 'number' && (!/^-?(?:\d+|\d*\.\d+)(?:e[+-]?\d+)?$/i.test(text) || !Number.isFinite(Number(text)))) ||
      (field.type === 'date' && (!/^\d{4}-\d\d-\d\d$/.test(text) || !Number.isFinite(Date.parse(text)) ||
        new Date(text).toISOString().slice(0, 10) !== text)))) throw invalid;
    return [name, text];
  });
  if (!entries.length && !message && !svg) throw invalid;
  return { fields: Object.fromEntries(entries), message, svg };
}
