import { useCallback, useEffect, useRef, useState } from 'react';
import { Check, ListFilter, Play, Plus, Trash2 } from 'lucide-react';
import { dispatch, errorMessage, type Entry, type EntryKind, type TaskEntry } from '../api';
import { Empty, ErrorText, Filter, Loading, Markdown, Modal, useActions, useDirty, useExternalChanges, useResource, useWorkspaceKey } from '../components/ui';
import { useLanguage } from '../i18n';
import { icons } from '../navigation';

type Draft = { title: string; body: string; status: string; branch: string; paths: string };
const defaultStatus: Record<EntryKind, string> = {
  rule: 'active', skill: 'active', memory: 'active', prompt: 'active', todo: 'not_started', issue: 'open', decision: 'draft', task: 'open',
};
const allowedStatuses: Record<EntryKind, string[]> = {
  rule: ['active', 'archived'], skill: ['draft', 'active', 'archived'], memory: ['active', 'archived'],
  prompt: ['draft', 'active', 'archived'], todo: ['not_started', 'in_progress', 'completed'],
  issue: ['open', 'answered', 'resolved', 'closed'], decision: ['draft', 'active', 'deprecated', 'archived'], task: [],
};

function makeDraft(kind: EntryKind, value?: Entry): Draft {
  return {
    title: value?.title ?? '', body: value?.body ?? '', status: value?.status ?? defaultStatus[kind], branch: '', paths: '',
  };
}

export function Entries({ projectId, kind, openId }: { projectId: string; kind: EntryKind; openId?: string }) {
  const { t, known, date } = useLanguage();
  const { confirm, notice } = useActions();
  const [selection, setSelection] = useState(openId);
  const [filter, setFilter] = useState('');
  const [changes, setChanges] = useState(false);
  const [mobileEditor, setMobileEditor] = useState(Boolean(openId));
  const read = useCallback(() => dispatch('list_entries', { project_id: projectId, kind }), [projectId, kind]);
  const entries = useResource(read);
  const shown = (entries.value ?? []).filter((item) => [item.title, item.body, known(item.status)].some((text) =>
    text?.toLocaleLowerCase().includes(filter.trim().toLocaleLowerCase())));
  const selected = selection ?? shown[0]?.id;
  useEffect(() => { if (!selection && selected) setSelection(selected); }, [selected, selection]);
  const listed = entries.value?.find((item) => item.id === selected);
  // 품질 보고서에서 목록 범위 밖의 기술 결정을 열 수 있다.
  const needsDirect = Boolean(openId && selected === openId && !listed);
  const readEntry = useCallback(() => dispatch('get_entry', { project_id: projectId, id: openId! }), [openId, projectId]);
  const direct = useResource(readEntry, needsDirect);
  const current = listed ?? (needsDirect && direct.value?.kind === kind ? direct.value : undefined);
  useExternalChanges(() => { entries.refresh(); if (needsDirect) direct.refresh(); });
  const Icon = icons[kind];
  useDirty(changes);

  const choose = async (id: string) => {
    if (id !== selected && changes && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setSelection(id);
    setMobileEditor(true);
  };
  useWorkspaceKey('n', () => void choose('new'));
  return <section className={`records entry-records ${mobileEditor ? 'mobile-editor' : ''}`}>
    <div className="record-list">
      <div className="list-head">
        <div className="list-heading"><h1>{t(kind)}</h1>
          <button className="icon-button accent-button" title={t(kind === 'task' ? 'createTask' : 'newEntry')} aria-label={t(kind === 'task' ? 'createTask' : 'newEntry')}
            onClick={() => void choose('new')}><Plus size={19} /></button></div>
        <Filter value={filter} onChange={setFilter} label={t('filterEntries')} icon={ListFilter} />
      </div>
      <div className="list-body">
        {entries.error && <ErrorText error={entries.error} onRetry={entries.refresh} />}
        {entries.loading && <Loading />}
        {!entries.loading && !entries.error && !shown.length && <p className="list-empty">{t(filter ? 'noResults' : 'noEntries')}</p>}
        {shown.map((item) => <button key={item.id} className="record-row" aria-current={item.id === selected ? 'true' : undefined} onClick={() => void choose(item.id)}>
          <Icon size={17} className="record-icon" />
          <span className="record-row-content"><strong>{item.title}</strong><small>{known(item.status)} · {date(item.updated_at)}</small></span>
        </button>)}
      </div>
    </div>
    {selected === 'new' || current ? <EntryEditor key={selected} projectId={projectId} kind={kind} entry={current}
      onDirty={setChanges} back={() => setMobileEditor(false)} onChange={(item) => {
        entries.setValue((previous) => [item, ...(previous ?? []).filter((entry) => entry.id !== item.id)]);
        setSelection(item.id);
        notice(t('saved'));
      }} onDelete={(id) => {
        entries.setValue((previous) => (previous ?? []).filter((item) => item.id !== id));
        setSelection(undefined);
        setMobileEditor(false);
        notice(t('deleted'));
      }} /> : needsDirect && (direct.loading || direct.error) ? <div className="record-loading">
        <button className="text-button mobile-back" onClick={() => setMobileEditor(false)}>‹ {t('back')}</button>
        {direct.loading ? <Loading /> : <ErrorText error={direct.error} onRetry={direct.refresh} />}
      </div> : <Empty icon={Icon} title={t('selectEntry')} action={<button className="button secondary" onClick={() => void choose('new')}><Plus size={16} />{t(kind === 'task' ? 'createTask' : 'newEntry')}</button>} />}
  </section>;
}

function EntryEditor({ projectId, kind, entry, onDirty, back, onChange, onDelete }: {
  projectId: string; kind: EntryKind; entry?: TaskEntry; onDirty: (dirty: boolean) => void; back: () => void;
  onChange: (entry: TaskEntry) => void; onDelete: (id: string) => void;
}) {
  const { t, known, date } = useLanguage();
  const { confirm } = useActions();
  const [draft, setDraft] = useState(() => makeDraft(kind, entry));
  const [preview, setPreview] = useState(Boolean(entry));
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const [finish, setFinish] = useState(false);
  const [result, setResult] = useState('');
  const [context, setContext] = useState<TaskEntry | undefined>(entry);
  const [base, setBase] = useState(entry);
  const entryId = entry?.id;
  const readRun = useCallback(() => dispatch('get_task_run', { project_id: projectId, id: entryId! }), [entryId, projectId]);
  const runDetails = useResource(readRun, kind === 'task' && Boolean(entry));
  useEffect(() => { if (runDetails.value) setContext(runDetails.value); }, [runDetails.value]);
  const requestKey = useRef('');
  const title = useRef<HTMLInputElement>(null);
  const task = kind === 'task';
  const taskOpen = entry && ['active', 'open', 'in_progress', 'running', 'blocked'].includes(entry.status);
  const dirty = JSON.stringify(draft) !== JSON.stringify(makeDraft(kind, base));
  // 편집하지 않은 화면은 에이전트의 수정을 바로 보여준다. 편집 중이면 저장할 때 충돌을 알린다.
  useEffect(() => {
    if (!entry || !base || entry.revision === base.revision || dirty) return;
    setBase(entry);
    setDraft(makeDraft(kind, entry));
  }, [base, dirty, entry, kind]);
  useEffect(() => { onDirty(dirty); }, [dirty, onDirty]);
  useEffect(() => { if (!entry) title.current?.focus(); }, [entry]);
  const Icon = icons[kind];

  const run = async (operation: () => Promise<void>) => {
    if (pending) return;
    setPending(true);
    setError('');
    try { await operation(); } catch (reason) { setError(errorMessage(reason)); } finally { setPending(false); }
  };
  const update = (saved: TaskEntry) => {
    setBase(saved);
    setDraft(makeDraft(kind, saved));
    setContext(saved);
    onDirty(false);
    onChange(saved);
    if (task && entry) runDetails.refresh();
  };
  const save = () => {
    if (!draft.title.trim() || (entry && !dirty)) return;
    void run(async () => {
      const values = { project_id: projectId, title: draft.title.trim(), body: draft.body };
      const saved = base;
      if (task) requestKey.current ||= crypto.randomUUID();
      update(task && !entry ? await dispatch('start_task', {
        ...values, request_key: requestKey.current, branch: draft.branch.trim() || undefined,
        paths: draft.paths.split(/\r?\n/).map((path) => path.trim()).filter(Boolean),
      }) : await dispatch('save_entry', { ...values, id: entry?.id, revision: entry && saved?.revision, kind, status: task ? undefined : draft.status }));
    });
  };
  useWorkspaceKey('s', save);

  const remove = async () => {
    if (!entry || !await confirm({ title: t('entryDelete'), description: entry.title, action: t('delete'), danger: true })) return;
    await run(async () => {
      await dispatch('delete_entry', { project_id: projectId, id: entry.id });
      onDirty(false);
      onDelete(entry.id);
    });
  };
  const resumeTask = () => {
    if (!entry) return;
    void run(async () => update(await dispatch('resume_task', { project_id: projectId, id: entry.id })));
  };
  const finishTask = () => {
    if (!entry || !result.trim()) return;
    void run(async () => {
      update(await dispatch('finish_task', { project_id: projectId, id: entry.id, body: result }));
      setFinish(false);
      setResult('');
    });
  };

  return <div className="document-editor entry-editor">
    <header className="editor-toolbar">
      <button className="text-button mobile-back" onClick={back}>‹ {t('back')}</button>
      <div className="segmented">
        <button aria-pressed={!preview} onClick={() => setPreview(false)}>{t('edit')}</button>
        <button aria-pressed={preview} onClick={() => setPreview(true)}>{t('preview')}</button>
      </div>
      {task && entry && <span className="chip">{known(entry.status)}</span>}
      <div className="toolbar-actions">
        {entry && <button className="icon-button" aria-label={t('delete')} title={t('delete')} onClick={() => void remove()} disabled={pending}><Trash2 size={17} /></button>}
        {task && entry && <><button className="button secondary compact" onClick={resumeTask} disabled={pending}><Play size={15} />{t('resumeTask')}</button>
            {taskOpen && <button className="button secondary compact" onClick={() => setFinish(true)} disabled={pending}><Check size={15} />{t('finishTask')}</button>}</>}
        <button className="button primary compact" onClick={save} disabled={pending || !draft.title.trim() || (!dirty && Boolean(entry))}>{t(pending ? 'saving' : task && !entry ? 'createTask' : 'save')}</button>
      </div>
    </header>
    <div className="editor-scroll"><div className="document-sheet">
      <ErrorText error={error} />
      <div className="document-kicker"><Icon size={15} />{t(kind)}</div>
      {preview ? <h1 className="document-title">{draft.title || t('untitled')}</h1>
        : <input ref={title} className="document-title title-input" placeholder={t('untitled')} aria-label={t('title')} value={draft.title} disabled={pending}
          onChange={(event) => setDraft({ ...draft, title: event.target.value })} />}
      {entry && <p className="document-date">{t('updated')} {date(entry.updated_at)}</p>}
      {!task && <label className="field entry-status"><span>{t('status')}</span><select value={draft.status} disabled={pending} onChange={(event) => setDraft({ ...draft, status: event.target.value })}>
        {[...new Set([...allowedStatuses[kind], draft.status])].map((status) => <option key={status} value={status}>{known(status)}</option>)}
      </select></label>}
      {preview ? <Markdown body={draft.body} />
        : <textarea className="markdown-input" aria-label={t(task ? 'taskRequest' : 'body')} placeholder={t('bodyPlaceholder')} value={draft.body} disabled={pending}
          onChange={(event) => setDraft({ ...draft, body: event.target.value })} />}
      {task && !entry && <div className="entry-metadata">
        <label className="field"><span>{t('branch')}</span><input value={draft.branch} disabled={pending} onChange={(event) => setDraft({ ...draft, branch: event.target.value })} /></label>
        <label className="field"><span>{t('paths')}</span><textarea value={draft.paths} disabled={pending} placeholder={t('pathsHint')} onChange={(event) => setDraft({ ...draft, paths: event.target.value })} /></label>
      </div>}
      {runDetails.loading && <Loading />}
      <ErrorText error={runDetails.error} onRetry={runDetails.refresh} />
      {task && context && <div className="task-context">
        {context.blockers?.length ? <ContextDetails title={t('blockers')} value={context.blockers} /> : null}
        {context.warnings?.length ? <ContextDetails title={t('warnings')} value={context.warnings} /> : null}
        {context.context != null && <ContextDetails title={t('context')} value={context.context} />}
      </div>}
    </div></div>
    {finish && <Modal title={t('finishTask')} onClose={() => { if (!pending) setFinish(false); }}>
      <label className="field"><span>{t('finishBody')}</span><textarea value={result} onChange={(event) => setResult(event.target.value)} rows={6} disabled={pending} /></label>
      <ErrorText error={error} />
      <div className="modal-actions"><button className="button secondary" disabled={pending} onClick={() => setFinish(false)}>{t('cancel')}</button>
        <button className="button primary" disabled={pending || !result.trim()} onClick={finishTask}>{t('finishTask')}</button></div>
    </Modal>}
  </div>;
}

function ContextDetails({ title, value }: { title: string; value: unknown }) {
  return <details open><summary>{title}</summary>
    {typeof value === 'string' ? <Markdown body={value} /> : <pre>{JSON.stringify(value, null, 2)}</pre>}
  </details>;
}
