import { createElement, useEffect, useMemo, useState, type ReactNode } from 'react';
import { dispatch, errorMessage } from '../api';
import { ErrorText, useActions } from '../components/ui';
import { useLanguage } from '../i18n';
import { scheduled, joinBody, menuKind, splitBody, type CustomMenu, type MenuField, type MenuTool } from '../menus';
import { prepareTool, toolResult, type ToolResult } from './menuRuntime';
import { BarcodeInput } from './BarcodeInput';
import { useKnowledgeLanguage } from './knowledgeLanguage';

type Definition = Pick<CustomMenu, 'html' | 'fields' | 'template' | 'tool' | 'layout'>;
type Entry = { title: string; body: string };

export function PropertyInput({ field, value, disabled, onChange }: {
  field: MenuField; value: string; disabled: boolean; onChange: (value: string) => void;
}) {
  const label = field.label ?? field.name;
  if (field.type === 'barcode') return <BarcodeInput name={label} value={value} disabled={disabled} onChange={onChange} />;
  if (field.type === 'checkbox') return <label className="field check-field"><input type="checkbox" checked={value === 'true'} disabled={disabled} onChange={(event) => onChange(String(event.target.checked))} /><span>{label}</span></label>;
  return <label className="field"><span>{label}</span>
    {field.type === 'select' ? <select value={value} disabled={disabled} onChange={(event) => onChange(event.target.value)}>
      {[...new Set(['', ...(field.options ?? []), value])].map((option) => <option value={option} key={option}>{option || '—'}</option>)}
    </select> : <input type={field.type} step={field.type === 'number' ? 'any' : undefined} value={value} disabled={disabled} onChange={(event) => onChange(event.target.value)} />}
  </label>;
}

// Parse in an inert template. Rebuild just the supported layout and field bindings.
// No source nodes, arbitrary attributes, URLs or event handlers reach the live DOM.
const tags = new Set(['section', 'div', 'h2', 'h3', 'p', 'strong', 'small', 'span', 'hr', 'br']);
function compose(root: DocumentFragment, fields: MenuField[], input: (field: MenuField) => ReactNode) {
  const remaining = new Map(fields.map(field => [field.name, field]));
  let budget = 500;
  const render = (parent: Node, depth: number): ReactNode[] => {
    const children: ReactNode[] = [];
    for (const node of parent.childNodes) {
      if (--budget < 0 || depth > 12) break;
      if (node.nodeType === Node.TEXT_NODE) children.push(node.textContent);
      if (!(node instanceof Element)) continue;
      const key = 'node-' + budget;
      if (node.localName === 'menu-field') {
        const field = remaining.get(node.getAttribute('name') ?? '');
        if (field) {
          remaining.delete(field.name);
          children.push(input(field));
        }
      } else if (tags.has(node.localName)) {
        const columns = node.localName === 'div' && node.getAttribute('data-columns');
        const className = columns === '2' || columns === '3' ? 'menu-columns-' + columns : undefined;
        const content = node.localName === 'hr' || node.localName === 'br' ? null : render(node, depth + 1);
        children.push(createElement(node.localName, { key, className }, content));
      }
    }
    return children;
  };
  return <>{render(root, 0)}<div className="menu-columns-2">{[...remaining.values()].map(input)}</div></>;
}

function LibraryAction({ tool, fields, values, rows, disabled, update, busy }: {
  tool: MenuTool; fields: MenuField[]; values: Map<string, string>; rows: Entry[]; disabled: boolean;
  update: (patch: ToolResult['fields']) => void; busy: (pending: boolean) => void;
}) {
  const text = useKnowledgeLanguage();
  const [result, setResult] = useState<ToolResult>();
  const [generation, setGeneration] = useState(0);
  const [error, setError] = useState('');
  const [run, setRun] = useState<Awaited<ReturnType<typeof prepareTool>>>();
  useEffect(() => {
    const controller = new AbortController();
    setError('');
    setRun(undefined);
    void prepareTool(tool, controller.signal).then(
      ready => { if (!controller.signal.aborted) setRun(() => ready); },
      reason => { if (!controller.signal.aborted) setError(errorMessage(reason)); },
    );
    return () => controller.abort();
  }, [tool, generation]);

  const execute = async () => {
    if (!run || disabled) return;
    busy(true);
    setError('');
    setResult(undefined);
    try {
      const select = (data: Map<string, string>) => Object.fromEntries(fields.map(({ name }) => [name, data.get(name) ?? '']));
      const input = { fields: select(values), rows: rows.slice(0, 100).map(row => select(new Map(splitBody(row.body).properties))) };
      if (JSON.stringify(input).length > 1000000) throw new Error(text('Reduce the number of matching records.', '검색으로 대상 기록을 줄여 주세요.'));
      const output = toolResult(await run(input), fields);
      update(output.fields);
      setResult(output);
    } catch (reason) { setError(errorMessage(reason)); }
    finally { busy(false); }
  };

  return <div className="menu-action">
    <div className="button-row">
      <button type="button" className="button secondary" disabled={!run || disabled} onClick={() => void execute()}>{tool.label}</button>
      <small>{!run && !error && text('Preparing libraries… ', '라이브러리 준비 중… ')}{tool.packages.join(' · ')}</small>
    </div>
    <ErrorText error={error} onRetry={!run ? () => setGeneration(n => n + 1) : undefined} />
    {result?.message && <output>{result.message}</output>}
    {result?.svg && <img alt={tool.label} src={'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(result.svg)} />}
  </div>;
}

export function MenuCapture({ menu, save, preview, dirty, rows }: {
  menu: Definition; rows: Entry[]; save: (entry: Entry) => Promise<void>; preview?: boolean; dirty?: (value: boolean) => void;
}) {
  const text = useKnowledgeLanguage();
  const { t } = useLanguage();
  const [values, setValues] = useState(new Map<string, string>());
  const [pending, setPending] = useState(false);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState('');
  const source = useMemo(() => {
    const template = document.createElement('template');
    if (typeof menu.html === 'string' && menu.html.length <= 20000) template.innerHTML = menu.html;
    return template.content;
  }, [menu.html]);
  const changed = pending || running || values.size > 0;
  useEffect(() => { dirty?.(changed); }, [changed, dirty]);
  useEffect(() => () => dirty?.(false), [dirty]);
  const title = values.get(menu.fields[0]?.name)?.trim();
  const submit = async () => {
    if (pending || running || !title) return;
    setPending(true);
    setError('');
    try {
      const body = joinBody(menu.fields.map(field => [field.name, values.get(field.name) ?? '']), menu.template);
      await save({ title, body });
      setValues(new Map());
    } catch (reason) { setError(errorMessage(reason)); }
    finally { setPending(false); }
  };
  // Keep tab-local values when switching to a list, but stop the camera and worker.
  if (!menu.fields.length || !menu.layout || menu.layout === 'list' || scheduled(menu.layout)) return null;
  return <form className="menu-capture" onSubmit={event => { event.preventDefault(); void submit(); }}>
    {compose(source, menu.fields, field => <PropertyInput key={field.name} field={field} disabled={pending || running}
      value={values.get(field.name) ?? ''} onChange={value => setValues(prev => {
        const next = new Map(prev);
        if (value) next.set(field.name, value.replace(/[\r\n]+/g, ' '));
        else next.delete(field.name);
        return next;
      })} />)}
    {menu.tool && <LibraryAction tool={menu.tool} fields={menu.fields} values={values} rows={rows} disabled={running || pending}
      busy={setRunning} update={patch => setValues(previous => {
        const next = new Map(previous);
        for (const [name, value] of Object.entries(patch)) {
          if (value) next.set(name, value);
          else next.delete(name);
        }
        return next;
      })} />}
    <ErrorText error={error} />
    <div className="button-row"><small>{menu.fields[0].label ?? menu.fields[0].name} · {text('Required, used as title', '필수 · 항목 제목으로 사용')}</small>
      <button className="button primary compact" disabled={pending || running || !title}>
        {preview ? text('Try adding', '추가해 보기') : pending ? t('saving') : text('Add record', '기록 추가')}
      </button>
    </div>
  </form>;
}

export function MenuEntry({ menu, projectId, refresh, dirty, rows }: {
  menu: CustomMenu; rows: Entry[]; projectId: string; refresh: () => void; dirty: (value: boolean) => void;
}) {
  const { notice } = useActions();
  const { t } = useLanguage();
  return <MenuCapture menu={menu} rows={rows} dirty={dirty} save={async entry => {
    await dispatch('save_document', { ...entry, project_id: projectId, kind: menuKind(menu), status: 'active', tags: [] });
    refresh();
    notice(t('saved'));
  }} />;
}
