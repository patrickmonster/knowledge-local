import { useTabSession } from '../tabSession';
import { useCallback, useEffect, useRef, useState } from 'react';
import { dispatch, errorMessage, type Entry, type EntryKind } from '../api';
import { ErrorText, Loading, Markdown, useActions, useDirty, useExternalChanges, useResource } from '../components/ui';
import { Entries } from './Entries';
import { RequestSuggestions } from './RequestSuggestions';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import type { PromptArgument, PromptSummary } from './knowledgeApi';

type Props = { projectId: string; kind: EntryKind; openId?: string };
const ruleCategories = ['commit', 'work', 'other'] as const;

function useRuleCategoryLabel() {
  const text = useKnowledgeLanguage();
  return (category: string) => ({
    commit: text('Commit', '커밋'),
    work: text('Work', '작업'),
    other: text('Other', '기타'),
  })[category as typeof ruleCategories[number]] ?? category;
}

type Draft = { title: string; body: string; status: string; category: string; name: string; description: string; aliases: string; arguments: PromptArgument[] };
function draftFor(entry?: Entry): Draft {
  const metadata = entry?.metadata;
  return {
    title: entry?.title ?? '', body: entry?.body ?? '', status: entry?.status ?? 'active',
    category: String(metadata?.category || 'other'), name: String(metadata?.name ?? ''),
    description: String(metadata?.description ?? ''), aliases: Array.isArray(metadata?.triggers) ? metadata.triggers.join('\n') : '',
    arguments: Array.isArray(metadata?.arguments) ? metadata.arguments : [],
  };
}

export function LibraryEntries(props: Props) {
  if (props.kind !== 'prompt' && props.kind !== 'rule') return <Entries {...props} />;
  return <Library key={`${props.projectId}:${props.kind}:${props.openId ?? ''}`} {...props} />;
}

function Library({ projectId, kind, openId }: Props) {
  const text = useKnowledgeLanguage();
  const { confirm, notice } = useActions();
  const prompt = kind === 'prompt';
  const categoryLabel = useRuleCategoryLabel();
  const [selected, setSelected] = useState(openId ?? '');
  const session = useTabSession();
  useEffect(() => { session?.remember({ record: selected && selected !== 'new' ? selected : undefined }); }, [selected, session]);
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState('');
  const [destination, setDestination] = useState('');
  const [dirty, setDirty] = useState(false);
  const [pending, setPending] = useState(false);
  const [copyError, setCopyError] = useState('');
  const [copying, setCopying] = useState(false);
  const read = useCallback(() => dispatch('list_entries', { project_id: projectId, kind, limit: 1000 }), [kind, projectId]);
  const readProjects = useCallback(() => dispatch('list_projects', {}), []);
  const entries = useResource(read);
  const projects = useResource(readProjects, !prompt);
  useDirty(dirty);
  useExternalChanges(entries.refresh);
  const current = entries.value?.find((entry) => entry.id === selected);
  const shown = (entries.value ?? []).filter((entry) => (!category || (entry.metadata?.category || 'other') === category) &&
    [entry.title, entry.body, entry.metadata?.name, entry.metadata?.category].some((value) =>
      typeof value === 'string' && value.toLowerCase().includes(query.trim().toLowerCase())));
  const categories = [...new Set([...ruleCategories, ...(entries.value ?? []).map((entry) => draftFor(entry).category)])];
  const choose = async (id: string) => {
    if (pending || id === selected) return;
    if (dirty && !await confirm({ title: text('Discard unsaved changes?', '저장하지 않은 변경을 취소할까요?'), action: text('Discard changes', '변경사항 버리기'), danger: true })) return;
    setDirty(false);
    setSelected(id);
  };
  return <section className="knowledge-library">
    <div className="knowledge-actions">
      <h1>{prompt ? text('Task prompts', '작업 프롬프트') : text('Rules', '규칙')}</h1>
      <button className="button primary compact" disabled={pending} onClick={() => void choose('new')}>{text('New', '새 항목')}</button>
    </div>
    <ErrorText error={entries.error} onRetry={entries.refresh} />
    {entries.loading && <Loading />}
    {!prompt && <RequestSuggestions projectId={projectId} kind="rule" entries={entries.value}
      added={item => entries.setValue(previous => [...(previous ?? []), item])} />}
    <div className="knowledge-library-grid">
      <div>
        <label className="field"><span>{text('Search', '검색')}</span><input value={query} onChange={(event) => setQuery(event.target.value)} /></label>
        {!prompt && <label className="field"><span>{text('Category', '분류')}</span><select value={category} onChange={(event) => setCategory(event.target.value)}>
          <option value="">{text('All categories', '모든 분류')}</option>{categories.map((item) => <option key={item} value={item}>{categoryLabel(item)}</option>)}</select></label>}
        {shown.map((entry) => <button className="record-row" disabled={pending} aria-current={entry.id === selected} key={entry.id} onClick={() => void choose(entry.id)}>{entry.title}</button>)}
        {!prompt && <details className="knowledge-panel"><summary>{text('Copy rules to another project', '다른 프로젝트로 규칙 복사')}</summary>
          <ErrorText error={copyError || projects.error} onRetry={projects.error ? projects.refresh : undefined} />
          <label className="field"><span>{text('Destination', '대상 프로젝트')}</span><select value={destination} onChange={(event) => setDestination(event.target.value)}>
            <option value="">{text('Choose project', '프로젝트 선택')}</option>
            {projects.value?.filter((project) => project.id !== projectId).map((project) => <option value={project.id} key={project.id}>{project.name}</option>)}
          </select></label>
          <button className="button secondary compact" disabled={copying || !destination || !shown.length} onClick={async () => {
            setCopyError('');
            setCopying(true);
            try {
              const result = await dispatch('copy_rules', { project_id: projectId, target_project_id: destination, ids: shown.map((entry) => entry.id) });
              notice(text(`Copied ${result.copied.length} rules`, `규칙 ${result.copied.length}개를 복사했습니다`));
            } catch (cause) { setCopyError(errorMessage(cause)); } finally { setCopying(false); }
          }}>{text('Copy shown rules', '표시된 규칙 복사')} ({shown.length})</button>
        </details>}
      </div>
      <div>
        {(current || selected === 'new') && <LibraryEditor key={selected} projectId={projectId} prompt={prompt} entry={current} onDirty={setDirty}
          pending={pending} setPending={setPending}
          save={(entry) => { entries.setValue((rows) => [entry, ...(rows ?? []).filter((row) => row.id !== entry.id)]); setSelected(entry.id); }}
          remove={() => { entries.setValue((rows) => rows?.filter((row) => row.id !== selected)); setSelected(''); }} />}
        {prompt && <PromptCall projectId={projectId} revisionKey={entries.value} />}
      </div>
    </div>
  </section>;
}

function LibraryEditor({ projectId, prompt, entry, onDirty, pending, setPending, save, remove }: {
  pending: boolean; setPending: (value: boolean) => void;
  projectId: string; prompt: boolean; entry?: Entry; onDirty: (value: boolean) => void; save: (entry: Entry) => void; remove: () => void;
}) {
  const text = useKnowledgeLanguage();
  const categoryLabel = useRuleCategoryLabel();
  const { confirm } = useActions();
  const [base, setBase] = useState(entry);
  const [draft, setDraft] = useState(() => draftFor(entry));
  const [error, setError] = useState('');
  const dirty = JSON.stringify(draft) !== JSON.stringify(draftFor(base));
  useEffect(() => { onDirty(dirty); }, [dirty, onDirty]);
  useEffect(() => {
    if (entry?.revision !== base?.revision && !dirty) { setBase(entry); setDraft(draftFor(entry)); }
  }, [entry, base, dirty]);
  const run = async (operation: () => Promise<void>) => {
    setError('');
    setPending(true);
    try { await operation(); } catch (cause) { setError(errorMessage(cause)); } finally { setPending(false); }
  };
  return <fieldset className="knowledge-panel" disabled={pending}>
    <ErrorText error={error} />
    <label className="field"><span>{text('Title', '제목')}</span><input value={draft.title} onChange={(event) => setDraft({ ...draft, title: event.target.value })} /></label>
    <label className="field"><span>{text('Status', '상태')}</span><select value={draft.status} onChange={(event) => setDraft({ ...draft, status: event.target.value })}>
      <option value="active">{text('Active', '사용')}</option>
      {prompt && <option value="draft">{text('Draft', '초안')}</option>}
      <option value="archived">{text('Archived', '보관')}</option>
    </select></label>
    {prompt ? <>
      <label className="field"><span>{text('Callable name', '호출 이름')}</span><input placeholder="deploy-check" value={draft.name} onChange={(event) => setDraft({ ...draft, name: event.target.value })} /></label>
      <label className="field"><span>{text('Description', '설명')}</span><input value={draft.description} onChange={(event) => setDraft({ ...draft, description: event.target.value })} /></label>
      <label className="field"><span>{text('Trigger aliases, one per line', '호출 문구(줄마다 하나)')}</span><textarea value={draft.aliases} onChange={(event) => setDraft({ ...draft, aliases: event.target.value })} /></label>
    </> : <label className="field"><span>{text('Category', '분류')}</span><select value={draft.category} onChange={(event) => setDraft({ ...draft, category: event.target.value })}>
      {[...new Set([...ruleCategories, draftFor(base).category])].map((category) => <option value={category} key={category}>{categoryLabel(category)}</option>)}
    </select></label>}
    <label className="field"><span>{text('Body', '본문')}</span><textarea className="markdown-input" value={draft.body} onChange={(event) => setDraft({ ...draft, body: event.target.value })} /></label>
    {prompt && <div>
      <strong>{text('Variables', '변수')}</strong>
      {draft.arguments.map((arg, index) => {
        const change = (patch: Partial<PromptArgument>) => setDraft({ ...draft, arguments: draft.arguments.map((item, at) => at === index ? { ...item, ...patch } : item) });
        return <div className="knowledge-panel" key={index}>
          <label className="field"><span>{text('Variable name', '변수 이름')}</span><input value={arg.name} onChange={(event) => change({ name: event.target.value })} /></label>
          <label className="field"><span>{text('Variable description', '변수 설명')}</span><input value={arg.description} onChange={(event) => change({ description: event.target.value })} /></label>
          <label><input type="checkbox" checked={arg.required} onChange={(event) => change({ required: event.target.checked })} />{text('Required', '필수')}</label>
          <button className="text-button" onClick={() => setDraft({ ...draft, arguments: draft.arguments.filter((_, at) => at !== index) })}>{text('Remove', '제거')}</button>
        </div>;
      })}
      <button className="text-button" disabled={draft.arguments.length >= 10} onClick={() => setDraft({ ...draft, arguments: [...draft.arguments, { name: '', description: '', required: true }] })}>{text('Add variable', '변수 추가')}</button>
    </div>}
    {draft.body && <details className="knowledge-panel"><summary>{text('Preview', '미리보기')}</summary><Markdown body={draft.body} /></details>}
    <div className="knowledge-actions">
      <button className="button primary compact" disabled={pending || !draft.title.trim() || (!dirty && Boolean(base))} onClick={() => void run(async () => {
        const saved = await dispatch('save_entry', {
          project_id: projectId, kind: prompt ? 'prompt' : 'rule', id: base?.id, revision: base?.revision,
          title: draft.title, body: draft.body, status: draft.status,
          metadata: prompt ? { name: draft.name.trim(), description: draft.description, triggers: draft.aliases.split(/\r?\n/).map((alias) => alias.trim()).filter(Boolean), arguments: draft.arguments }
            : { category: draft.category.trim() },
        });
        setBase(saved);
        setDraft(draftFor(saved));
        onDirty(false);
        save(saved);
      })}>{text('Save', '저장')}</button>
      {entry && <button className="text-button" disabled={pending} onClick={() => void run(async () => {
        if (!await confirm({ title: text('Delete entry?', '항목을 삭제할까요?'), action: text('Delete', '삭제'), danger: true })) return;
        await dispatch('delete_entry', { project_id: projectId, id: entry.id, revision: base?.revision });
        onDirty(false);
        remove();
      })}>{text('Delete', '삭제')}</button>}
    </div>
  </fieldset>;
}

function PromptCall({ projectId, revisionKey }: { projectId: string; revisionKey?: Entry[] }) {
  const text = useKnowledgeLanguage();
  const [request, setRequest] = useState('');
  const [selected, setSelected] = useState<PromptSummary>();
  const [candidates, setCandidates] = useState<PromptSummary[]>([]);
  const [values, setValues] = useState<Record<string, string>>({});
  const [instructions, setInstructions] = useState('');
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState(false);
  const read = useCallback(() => dispatch('list_callable_triggers', { project_id: projectId }), [projectId]);
  const callable = useResource(read);
  const { refresh: refreshCallable } = callable;
  const previousEntries = useRef(revisionKey);
  useEffect(() => {
    if (previousEntries.current !== revisionKey) {
      previousEntries.current = revisionKey;
      refreshCallable();
    }
  }, [revisionKey, refreshCallable]);
  const invoke = async (item?: PromptSummary, args?: Record<string, string>) => {
    setBusy(true);
    setMessage('');
    setInstructions('');
    setCandidates([]);
    if (!args) setValues({});
    try {
      const result = await dispatch('get_task_prompt', { project_id: projectId, ...(item ? { id: item.id } : { request }), arguments: args });
      if (result.matched) {
        setSelected(result.prompt);
        if (result.missing_arguments.length) setMessage(`${text('Required variables', '필수 변수')} · ${result.missing_arguments.join(', ')}`);
        else setInstructions(result.instructions);
      } else {
        setSelected(undefined);
        setCandidates(result.candidates ?? []);
        setMessage(result.candidates?.length ? text('Choose a matching prompt', '일치하는 프롬프트 선택') : text('No matching prompt', '일치하는 프롬프트 없음'));
      }
    } catch (cause) { setMessage(errorMessage(cause)); } finally { setBusy(false); }
  };
  return <details className="knowledge-panel">
    <summary>{text('Callable triggers', '호출 문구')}</summary>
    <ErrorText error={callable.error} onRetry={callable.refresh} />
    <ul>{callable.value?.map((item) => <li key={item.id}><button className="text-button" disabled={busy} onClick={() => void invoke(item)}>{item.name}</button> {item.triggers.join(' · ')}</li>)}</ul>
    <form onSubmit={(event) => { event.preventDefault(); if (request.trim()) void invoke(); }}>
      <label className="field"><span>{text('Natural-language request', '자연어 요청')}</span><input value={request} onChange={(event) => setRequest(event.target.value)} /></label>
      <button className="button secondary compact" disabled={busy || !request.trim()}>{text('Find prompt', '프롬프트 찾기')}</button>
    </form>
    {message && <p role="status">{message}</p>}
    {candidates.map((candidate) => <div key={candidate.id}><button className="text-button" disabled={busy} onClick={() => void invoke(candidate)}>{candidate.title} · {candidate.name}</button></div>)}
    {selected && selected.arguments.length > 0 && <form onSubmit={(event) => { event.preventDefault(); void invoke(selected, values); }}>
      {selected.arguments.map((argument) => <label className="field" key={argument.name}><span>{argument.name}{argument.required ? ' *' : ''} {argument.description}</span>
        <input maxLength={4000} value={values[argument.name] ?? ''} onChange={(event) => setValues({ ...values, [argument.name]: event.target.value })} /></label>)}
      <button className="button secondary compact" disabled={busy}>{text('Fill variables', '변수 적용')}</button>
    </form>}
    {instructions && <pre>{instructions}</pre>}
  </details>;
}
