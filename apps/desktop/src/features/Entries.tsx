import { useCallback, useEffect, useRef, useState } from 'react';
import { Check, ListFilter, Play, Plus, Trash2 } from 'lucide-react';
import { dispatch, errorMessage, type Entry, type EntryKind, type TaskEntry, type StructuredTaskDocument } from '../api';
import { Empty, ErrorText, Filter, Loading, Markdown, Modal, useActions, useDirty, useExternalChanges, useResource, useWorkspaceKey } from '../components/ui';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import { useLanguage } from '../i18n';
import { ProjectReferences, TaskProjects } from './TaskProjects';
import { useTabSession } from '../tabSession';
import { TodoChatLinks, useTodoChats, type TodoChats } from './workflow/TodoChats';
import { TodoBoard } from './workflow/TodoBoard';
import { RequestSuggestions } from './RequestSuggestions';
import { ImportSkillButton } from './SkillImport';
import { icons } from '../navigation';
import { IssueConversation, TaskActions, TaskCleanup, TaskTodoSelect, type TodoView, WorkflowFields, lines, todoStatuses, useWorkflowLanguage } from './workflow/Workflow';

type Draft = { title: string; body: string; status: string; branch: string; paths: string; todoId: string; related: string[]; metadata: Record<string, unknown> };
const defaultStatus: Record<EntryKind, string> = {
  rule: 'active', skill: 'active', memory: 'active', prompt: 'active', todo: 'not_started', issue: 'open', decision: 'draft', task: 'open',
};
const allowedStatuses: Record<EntryKind, string[]> = {
  rule: ['active', 'archived'], skill: ['draft', 'active', 'archived'], memory: ['active', 'archived'],
  prompt: ['draft', 'active', 'archived'], todo: todoStatuses,
  issue: ['open', 'in_progress', 'blocked', 'resolved', 'closed'], decision: ['draft', 'active', 'deprecated', 'archived'], task: [],
};

function makeDraft(kind: EntryKind, value?: Entry, initialStatus?: string): Draft {
  return {
    title: value?.title ?? '', body: value?.body ?? '', status: value?.status ?? initialStatus ?? defaultStatus[kind], branch: '', paths: '', todoId: '', related: [], metadata: value?.metadata ?? (kind === 'issue' ? { issue_kind: 'question' } : {}),
  };
}

type OpenRelated = (target: 'documents' | 'task' | 'todo' | 'issue', id: string) => void;

export function Entries({ projectId, kind, openId, openRelated, openChat }: { openChat?: TodoChats['open']; projectId: string; kind: EntryKind; openId?: string; openRelated?: OpenRelated }) {
  const { t, date } = useLanguage();
  const { confirm, notice } = useActions();
  const w = useWorkflowLanguage();
  const [selection, setSelection] = useState(openId);
  const [filter, setFilter] = useState('');
  const session = useTabSession();
  const todo = kind === 'todo';
  const chats = useTodoChats(projectId, todo, openChat);
  const [todoView, setTodoView] = useState<TodoView>(session?.snapshot.todoView ?? 'list');
  const [newStatus, setNewStatus] = useState(defaultStatus.todo);
  useEffect(() => {
    session?.remember({ record: selection === 'new' ? undefined : selection, todoView: todo ? todoView : undefined });
  }, [session, selection, todo, todoView]);
  const [issueKind, setIssueKind] = useState('');
  const [changes, setChanges] = useState(false);
  const [mobileEditor, setMobileEditor] = useState(Boolean(openId));
  const read = useCallback(() => {
    if (kind === 'todo') return Promise.all(['active', 'completed'].map(status =>
      dispatch('list_todos', { project_id: projectId, status, limit: 1000 }))).then(groups => groups.flat());
    if (kind === 'issue') return dispatch('list_issues', { project_id: projectId, status: 'all' });
    // Generic task entries remain visible alongside runs.
    return dispatch('list_entries', { project_id: projectId, kind });
  }, [projectId, kind]);
  const entries = useResource(read);
  const shown = todo ? [] : (entries.value ?? []).filter((item) =>
    (kind !== 'issue' || !issueKind || (item.metadata?.issue_kind ?? 'issue') === issueKind) &&
    [item.title, item.body, w(item.status), String(item.metadata?.category ?? ''), String(item.metadata?.tags ?? ''), String(item.metadata?.resolution_note ?? '')]
      .some((text) => text?.toLocaleLowerCase().includes(filter.trim().toLocaleLowerCase())));
  const selected = selection ?? (todo ? undefined : shown[0]?.id);
  const trackEdits = useCallback((dirty: boolean) => {
    // Pin the implicit first result before filtering can replace its editor.
    if (dirty && selected) setSelection(selected);
    setChanges(dirty);
  }, [selected]);
  const listed = entries.value?.find((item) => item.id === selected);
  // 품질 보고서에서 목록 범위 밖의 기술 결정을 열 수 있다.
  const needsDirect = Boolean(selected && selected !== 'new' && !listed && (kind === 'todo' || selected === openId));
  const readEntry = useCallback(() => dispatch('get_entry', { project_id: projectId, id: selected! }), [selected, projectId]);
  const direct = useResource(readEntry, needsDirect);
  const current = listed ?? (needsDirect && direct.value?.id === selected && direct.value?.kind === kind ? direct.value : undefined);
  useExternalChanges(() => { entries.refresh(); if (needsDirect) direct.refresh(); });
  const Icon = icons[kind];
  useDirty(changes);

  const choose = async (id: string, status = defaultStatus.todo) => {
    if (id !== selected && changes && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    if (id === 'new' && selected === 'new') return;
    setNewStatus(status);
    setSelection(id);
    setMobileEditor(true);
  };
  const changeListScope = async (change: () => void) => {
    if (changes && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setSelection(undefined);
    setChanges(false);
    change();
  };
  const back = () => {
    if (!todo) { setMobileEditor(false); return; }
    void changeListScope(() => setMobileEditor(false));
  };
  useWorkspaceKey('n', () => void choose('new'));
  return <section className={`records entry-records ${kind === 'todo' ? 'workflow-records' : ''} ${mobileEditor ? 'mobile-editor' : ''}`}>
    <div className="record-list" inert={todo && mobileEditor}>
      {kind === 'todo' ? <>
        {entries.error && <ErrorText error={entries.error} onRetry={entries.refresh} />}
        {entries.loading && <Loading />}
        <TodoBoard chats={chats} projectId={projectId} items={entries.value ?? []} choose={choose} refresh={entries.refresh}
          view={todoView} setView={setTodoView} create={status => void choose('new', status)}
          openIssue={id => openRelated?.('issue', id)} />
      </> : <>
      <div className="list-head">
        <div className="list-heading"><h1>{t(kind)}</h1>
          <button className="icon-button accent-button" title={t(kind === 'task' ? 'createTask' : 'newEntry')} aria-label={t(kind === 'task' ? 'createTask' : 'newEntry')}
            onClick={() => void choose('new')}><Plus size={19} /></button></div>
        <Filter value={filter} onChange={setFilter} label={t('filterEntries')} icon={ListFilter} />
        {kind === 'skill' && <ImportSkillButton projectId={projectId} />}
        {kind === 'issue' && <select aria-label={w('issue_kind')} value={issueKind} onChange={(event) => { const next = event.target.value; void changeListScope(() => setIssueKind(next)); }}>
          <option value="">{w('allIssueKinds')}</option>
          <option value="question">{w('question')}</option>
          <option value="issue">{w('issue')}</option>
        </select>}
        {kind === 'task' && <TaskCleanup projectId={projectId} refresh={entries.refresh} />}
      </div>
      <div className="list-body">
        {kind === 'skill' && <RequestSuggestions projectId={projectId} kind="skill" entries={entries.value}
          added={item => entries.setValue(previous => [...(previous ?? []), item])} />}
        {entries.error && <ErrorText error={entries.error} onRetry={entries.refresh} />}
        {entries.loading && <Loading />}
        {!entries.loading && !entries.error && !shown.length && <p className="list-empty">{t(filter ? 'noResults' : 'noEntries')}</p>}
        {shown.map((item) => <button key={item.id} className="record-row" aria-current={item.id === selected ? 'true' : undefined} onClick={() => void choose(item.id)}>
          <Icon size={17} className="record-icon" />
          <span className="record-row-content"><strong>{item.title}</strong><small>{kind === 'issue' ? `${w(String(item.metadata?.issue_kind ?? 'issue'))} · ` : ''}{w(item.status)} · {date(item.updated_at)}</small></span>
        </button>)}
      </div></>}
    </div>
    {todo && mobileEditor && <button className="todo-scrim" aria-label={t('close')} onClick={back} />}
    {selected === 'new' || current ? <EntryEditor chats={chats} key={selected} initialStatus={todo ? newStatus : undefined} projectId={projectId} kind={kind} entry={current} openRelated={openRelated}
      onDirty={trackEdits} back={back} onChange={(item) => {
        entries.setValue((previous) => [item, ...(previous ?? []).filter((entry) => entry.id !== item.id)]);
        setSelection(item.id);
        if (kind === "todo") entries.refresh();
        notice(t('saved'));
      }} onDelete={(id) => {
        entries.setValue((previous) => (previous ?? []).filter((item) => item.id !== id));
        setSelection(undefined);
        setMobileEditor(false);
        notice(t('deleted'));
      }} /> : needsDirect ? <div className="record-loading">
        <button className="text-button mobile-back" onClick={back}>‹ {t('back')}</button>
        {direct.loading ? <Loading /> : <ErrorText error={direct.error || t('noResults')} onRetry={direct.refresh} />}
      </div> : todo ? null : <Empty icon={Icon} title={t('selectEntry')} action={<button className="button secondary" onClick={() => void choose('new')}><Plus size={16} />{t(kind === 'task' ? 'createTask' : 'newEntry')}</button>} />}
  </section>;
}

function EntryEditor({ chats, projectId, kind, initialStatus, entry, onDirty, back, onChange, onDelete, openRelated }: {
  chats: TodoChats; projectId: string; kind: EntryKind; initialStatus?: string; entry?: TaskEntry; openRelated?: OpenRelated; onDirty: (dirty: boolean) => void; back: () => void;
  onChange: (entry: TaskEntry) => void; onDelete: (id: string) => void;
}) {
  const { t, date } = useLanguage();
  const { confirm } = useActions();
  const text = useKnowledgeLanguage();
  const w = useWorkflowLanguage();
  const [draft, setDraft] = useState(() => makeDraft(kind, entry, initialStatus));
  const backButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (kind === 'todo' && entry?.id) backButton.current?.focus();
  }, [kind, entry?.id]);
  const [preview, setPreview] = useState(Boolean(entry));
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const [finish, setFinish] = useState(false);
  const [result, setResult] = useState('');
  const [resultStatus, setResultStatus] = useState('completed');
  const [prUrls, setPrUrls] = useState('');
  const [decisions, setDecisions] = useState('');
  const [documents, setDocuments] = useState<StructuredTaskDocument[]>([]);
  const [context, setContext] = useState<TaskEntry | undefined>(entry);
  const [base, setBase] = useState(entry);
  const [session, setSession] = useState(entry?.session_id);
  const entryId = entry?.id;
  const readRun = useCallback(() => dispatch('get_task_run', { project_id: projectId, id: entryId!, include_start_projects: true }), [entryId, projectId]);
  const runDetails = useResource(readRun, kind === 'task' && Boolean(entry));
  useExternalChanges(() => { if (kind === 'task' && entryId) runDetails.refresh(); });
  useEffect(() => {
    if (runDetails.value) {
      setContext(runDetails.value);
      setSession((current) => current ?? runDetails.value?.session_id);
    }
  }, [runDetails.value]);
  const startRequest = useRef<{ fingerprint: string; key: string }>(undefined);
  const title = useRef<HTMLInputElement>(null);
  const task = kind === 'task';
  const taskOpen = entry && !context?.finished_at && ['active', 'open', 'in_progress', 'running', 'blocked'].includes(context?.status ?? entry.status);
  const sessionChanged = Boolean(context?.session_id && session !== context.session_id);
  const dirty = JSON.stringify(draft) !== JSON.stringify(makeDraft(kind, base, initialStatus));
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
    if (saved.session_id) {
      setContext(saved);
      setSession(saved.session_id);
    }
    onDirty(false);
    onChange(saved);
    if (task && entry) runDetails.refresh();
  };
  const save = () => {
    if (!draft.title.trim() || (entry && !dirty)) return;
    void run(async () => {
      const values = { project_id: projectId, title: draft.title.trim(), body: draft.body };
      const saved = base;
      if (task && !entry) {
        const input = { ...values, branch: draft.branch.trim() || undefined, paths: lines(draft.paths), todo_id: draft.todoId || undefined, related_project_ids: draft.related };
        const fingerprint = JSON.stringify(input);
        if (startRequest.current?.fingerprint !== fingerprint) {
          startRequest.current = { fingerprint, key: crypto.randomUUID() };
        }
        update(await dispatch('start_task', { ...input, request_key: startRequest.current.key }));
        return;
      }
      update(await dispatch('save_entry', {
        ...values, id: entry?.id, revision: entry && saved?.revision, kind,
        status: task || (entry?.status === draft.status && kind === 'todo') ? undefined : draft.status,
        metadata: kind === 'issue' || kind === 'todo' ? {
          ...draft.metadata,
          ...(typeof draft.metadata.tags === 'string' ? { tags: draft.metadata.tags.split(',').map((tag) => tag.trim()).filter(Boolean) } : {}),
        } : kind === 'decision' ? draft.metadata : undefined,
      }));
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
  const resumeTask = async () => {
    if (!entry || !context?.session_id) return;
    const takeover = context.finished_at == null;
    if (takeover && !await confirm({ title: t('takeoverTask'), description: entry.title, action: t('takeoverTask') })) return;
    await run(async () => {
      update(await dispatch('resume_task', {
        project_id: projectId, id: entry.id, revision: context.revision,
        takeover_session_id: takeover ? context.session_id : undefined,
      }));
      setFinish(false);
      setResult(''); setPrUrls(''); setDecisions(''); setDocuments([]);
    });
  };
  const finishTask = () => {
    if (!entry || !result.trim() || sessionChanged) return;
    void run(async () => {
      update(await dispatch('finish_task', { project_id: projectId, id: entry.id, revision: base?.revision, body: result,
        session_id: session, status: resultStatus, pull_requests: lines(prUrls), decisions,
        documents: documents.filter(({ title, body }) => title.trim() && body.trim()),
      }));
      setFinish(false);
      setResult(''); setPrUrls(''); setDecisions(''); setDocuments([]);
    });
  };

  return <div className="document-editor entry-editor" onKeyDown={event => {
    if (kind === 'todo' && event.key === 'Escape' && !pending && !document.querySelector('dialog[open]')) back();
  }}>
    <header className="editor-toolbar">
      <button ref={backButton} className="text-button mobile-back" onClick={back} disabled={pending}>‹ {t('back')}</button>
      <div className="segmented">
        <button aria-pressed={!preview} onClick={() => setPreview(false)}>{t('edit')}</button>
        <button aria-pressed={preview} onClick={() => setPreview(true)}>{t('preview')}</button>
      </div>
      {task && entry && <span className="chip">{w(context?.status ?? entry.status)}</span>}
      <div className="toolbar-actions">
        {entry && <button className="icon-button" aria-label={t('delete')} title={t('delete')} onClick={() => void remove()} disabled={pending}><Trash2 size={17} /></button>}
        {task && entry && <>{(context?.status ?? entry.status) !== 'abandoned' && <button className="button secondary compact" onClick={() => void resumeTask()} disabled={pending || dirty || !context?.session_id}><Play size={15} />{t(taskOpen ? 'takeoverTask' : 'resumeTask')}</button>}
            {taskOpen && context?.status !== 'abandoned' && <button className="button secondary compact" onClick={() => setFinish(true)} disabled={pending || !session || sessionChanged}><Check size={15} />{t('finishTask')}</button>}</>}
        <button className="button primary compact" onClick={save} disabled={pending || !draft.title.trim() || (!dirty && Boolean(entry))}>{t(pending ? 'saving' : task && !entry ? 'createTask' : 'save')}</button>
      </div>
    </header>
    <div className="editor-scroll"><div className="document-sheet">
      <ErrorText error={error || (sessionChanged ? t('taskSessionChanged') : '')} />
      {base?.similar_decisions?.map((item) => <div className="knowledge-panel" key={item.id}>
        <small>{item.reason === 'possible_conflict' ? text('Possible conflict', '충돌 후보') : text('Similar decision', '비슷한 결정')}</small>
        <div>{item.title}</div>
      </div>)}
      <div className="document-kicker"><Icon size={15} />{t(kind)}</div>
      {preview ? <h1 className="document-title">{draft.title || t('untitled')}</h1>
        : <input ref={title} className="document-title title-input" placeholder={t('untitled')} aria-label={t('title')} value={draft.title} disabled={pending}
          onChange={(event) => setDraft({ ...draft, title: event.target.value })} />}
      {entry && <p className="document-date">{t('updated')} {date(entry.updated_at)}</p>}
      {kind === 'decision' && <label className="field"><span>{text('Decision topic', '결정 주제')}</span>
        <input value={String(draft.metadata.key ?? draft.metadata.topic ?? '')} disabled={pending} onChange={(event) => {
          const topic = event.target.value;
          setDraft({ ...draft, metadata: { ...draft.metadata, key: topic, topic } });
        }} />
      </label>}
      {!task && <label className="field entry-status"><span>{t('status')}</span><select value={draft.status} disabled={pending} onChange={(event) => setDraft({ ...draft, status: event.target.value })}>
        {[...new Set([...allowedStatuses[kind], draft.status])].map((status) => <option key={status} value={status}>{w(status)}</option>)}
      </select></label>}
      {kind === 'todo' && entry && <TodoChatLinks chats={chats} projectId={projectId} todoId={entry.id} disabled={pending} />}
      {preview ? <Markdown body={draft.body} />
        : <textarea className="markdown-input" aria-label={t(task ? 'taskRequest' : 'body')} placeholder={t('bodyPlaceholder')} value={draft.body} disabled={pending}
          onChange={(event) => setDraft({ ...draft, body: event.target.value })} />}
      {(kind === 'issue' || kind === 'todo') && <WorkflowFields projectId={projectId} entry={entry} kind={kind} values={draft.metadata}
        status={draft.status} setValues={(metadata) => setDraft({ ...draft, metadata })} disabled={pending || preview} />}
      {kind === 'issue' && entry && <IssueConversation entry={entry} openRelated={openRelated} disabled={pending || dirty || sessionChanged} update={update} />}
      {task && !entry && <div className="entry-metadata">
        <TaskProjects projectId={projectId} selected={draft.related} onChange={related => setDraft({ ...draft, related })} disabled={pending} />
        <TaskTodoSelect projectId={projectId} value={draft.todoId} setValue={(todoId) => setDraft({ ...draft, todoId })} disabled={pending} />
        <label className="field"><span>{t('branch')}</span><input value={draft.branch} disabled={pending} onChange={(event) => setDraft({ ...draft, branch: event.target.value })} /></label>
        <label className="field"><span>{t('paths')}</span><textarea value={draft.paths} disabled={pending} placeholder={t('pathsHint')} onChange={(event) => setDraft({ ...draft, paths: event.target.value })} /></label>
      </div>}
      {runDetails.loading && <Loading />}
      <ErrorText error={runDetails.error} onRetry={runDetails.refresh} />
      {task && context && <div className="task-context">
        {context.session_id && <TaskActions task={context} opened={Boolean(taskOpen && context.status !== 'abandoned')} disabled={pending || dirty || sessionChanged} update={update} />}
        <ProjectReferences context={context.context} />
        {context.start_snapshot != null && <ContextDetails title={w('startSnapshot')} value={context.start_snapshot} />}
        {context.decision_candidates?.length ? <ContextDetails title={w('candidate')} value={context.decision_candidates} /> : null}
        {context.blockers?.length ? <ContextDetails title={t('blockers')} value={context.blockers} /> : null}
        {context.warnings?.length ? <ContextDetails title={t('warnings')} value={context.warnings} /> : null}
        {context.context != null && <ContextDetails title={t('context')} value={context.context} />}
      </div>}
    </div></div>
    {finish && <Modal title={t('finishTask')} onClose={() => { if (!pending) setFinish(false); }}>
      <label className="field"><span>{t('finishBody')}</span><textarea value={result} onChange={(event) => setResult(event.target.value)} rows={6} disabled={pending} /></label>
      <label className="field"><span>{t('status')}</span><select value={resultStatus} onChange={(event) => setResultStatus(event.target.value)}>
        {['completed', 'partial', 'blocked', 'cancelled'].map((status) => <option key={status} value={status}>{w(status)}</option>)}
      </select></label>
      <label className="field"><span>{w('pullRequests')}</span><textarea value={prUrls} onChange={(event) => setPrUrls(event.target.value)} rows={2} /></label>
      <label className="field"><span>{w('decisions')}</span><textarea value={decisions} onChange={(event) => setDecisions(event.target.value)} rows={2} /></label>
      <details><summary>{w('documents')}</summary>
        {documents.map((document, index) => <div className="workflow-panel" key={index}>
          <label className="field"><span>{w('issue_kind')}</span><select value={document.kind}
            onChange={(event) => setDocuments(documents.map((item, i) => i === index ? { ...item, kind: event.target.value } : item))}>
            {['reference', 'decision', 'brief', 'history'].map((kind) => <option key={kind} value={kind}>{w(kind)}</option>)}
          </select></label>
          <label className="field"><span>{t('title')}</span><input value={document.title}
            onChange={(event) => setDocuments(documents.map((item, i) => i === index ? { ...item, title: event.target.value } : item))} /></label>
          <label className="field"><span>{t('body')}</span><textarea value={document.body}
            onChange={(event) => setDocuments(documents.map((item, i) => i === index ? { ...item, body: event.target.value } : item))} /></label>
          <button className="button secondary compact" onClick={() => setDocuments(documents.filter((_, i) => i !== index))}>{t('delete')}</button>
        </div>)}
        <button className="button secondary compact" onClick={() => setDocuments([...documents, { kind: 'reference', title: '', body: '', status: 'draft' }])}>{w('addDocument')}</button>
      </details>
      <ErrorText error={error} />
      <div className="modal-actions"><button className="button secondary" disabled={pending} onClick={() => setFinish(false)}>{t('cancel')}</button>
        <button className="button primary" disabled={pending || !result.trim() || sessionChanged} onClick={finishTask}>{t('finishTask')}</button></div>
    </Modal>}
  </div>;
}

function ContextDetails({ title, value }: { title: string; value: unknown }) {
  return <details open><summary>{title}</summary>
    {typeof value === 'string' ? <Markdown body={value} /> : <pre>{JSON.stringify(value, null, 2)}</pre>}
  </details>;
}
