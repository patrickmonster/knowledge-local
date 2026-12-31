import { Attachments } from '../Attachments';
import { useCallback, useState, type DragEvent } from 'react';
import { dispatch, errorMessage, type Entry, type TaskEntry } from '../../api';
import { ErrorText, Markdown, useActions, useResource } from '../../components/ui';
import { useLanguage } from '../../i18n';
import './workflow.css';

export const todoStatuses = ['not_started', 'in_progress', 'in_review', 'checklist', 'pending_release', 'idea', 'completed'];
type RecordArg = { project_id: string; id: string; revision?: number };
type WorkArea = { id: string; name: string; description: string; assignee_label: string };
export type TodoView = 'list' | 'board' | 'timeline' | 'completed';
type WorkflowEntry = Entry & {
  session_id?: string | null; stale?: boolean; idle_days?: number; issue_count?: number; blocking_issues?: number;
  parent_title?: string; subtask_count?: number; subtasks_completed?: number; open_blocker_count?: number;
};
type IssueMessage = { id: string; body: string; kind: 'answer' | 'comment' | 'follow_up'; author_label?: string; created_at: string; edited_at?: string; history?: { body: string; replaced_at: string }[] };
declare module '../../api' {
  interface Operations {
    list_todos: [{ project_id: string; status?: string; resolution?: string }, WorkflowEntry[]];
    list_issues: [{ project_id: string; status?: string }, Entry[]];
    list_task_runs: [{ project_id: string; status?: string }, TaskEntry[]];
    move_todo: [RecordArg & { status?: string; priority?: string; before_id?: string }, WorkflowEntry];
    get_issue: [RecordArg, WorkflowEntry];
    answer_issue: [RecordArg & { body: string; assignee_label?: string }, Entry];
    comment_issue: [RecordArg & { body: string; assignee_label?: string }, Entry];
    follow_up_issue: [RecordArg & { body: string; assignee_label?: string }, Entry];
    edit_issue_message: [RecordArg & { message_id: string; body: string }, Entry];
    publish_issue_answer: [RecordArg, Entry];
    list_work_areas: [{ project_id: string }, WorkArea[]];
    set_work_area: [{ project_id: string; id?: string; name: string; description?: string; assignee_label?: string }, WorkArea];
    delete_work_area: [RecordArg, unknown];
    link_task_todo: [RecordArg & { todo_id: string; session_id?: string }, TaskEntry];
    heartbeat_task: [RecordArg & { session_id?: string }, TaskEntry];
    refresh_task_context: [RecordArg & { session_id?: string }, TaskEntry];
    close_task_run: [RecordArg & { reason: string; session_id?: string }, TaskEntry];
    cleanup_stale_task_runs: [{ project_id: string; older_than_days?: number; apply?: boolean; reason?: string; expected_task_ids?: string[] }, { applied: boolean; tasks: TaskEntry[] }];
    record_context_feedback: [RecordArg & { session_id?: string; used_sources: string[]; misleading_sources: string[]; missing_knowledge: string[] }, unknown];
  }
}

const labels = {
  not_started: ['시작 전', 'To do'],
  in_progress: ['진행 중', 'In progress'],
  in_review: ['검토 대기', 'In review'],
  checklist: ['체크리스트', 'Checklist'],
  pending_release: ['반영 대기', 'Pending release'],
  idea: ['아이디어', 'Idea'],
  completed: ['완료', 'Completed'],
  abandoned: ['중단됨', 'Abandoned'],
  list: ['목록', 'List'],
  board: ['보드', 'Board'],
  timeline: ['타임라인', 'Timeline'],
  allResolutions: ['모든 종료 유형', 'All resolutions'],
  noCompleted: ['표시할 완료 항목이 없습니다', 'No completed to-dos to show'],
  relatedTodos: ['관련 할 일 추천', 'Suggested to-dos'],
  priority: ['우선순위', 'Priority'],
  high: ['높음', 'High'],
  medium: ['보통', 'Medium'],
  low: ['낮음', 'Low'],
  category: ['분류', 'Category'],
  progress: ['진행률 (%)', 'Progress (%)'],
  start_date: ['시작일', 'Start date'],
  due_date: ['마감일', 'Due date'],
  branch: ['작업 브랜치', 'Branch'],
  parent_id: ['상위 할 일', 'Parent to-do'],
  blocked_by: ['선행 할 일', 'Predecessors'],
  resolution: ['종료 유형', 'Resolution'],
  done: ['완료', 'Done'],
  dropped: ['폐기', 'Discarded'],
  resolution_note: ['종료 사유', 'Resolution reason'],
  hold: ['수동 반영 확인', 'Hold for manual release'],
  stale: ['정체', 'Stale'],
  staleOnly: ['정체만', 'Stale only'],
  issue: ['이슈', 'Issue'],
  question: ['질의', 'Question'],
  blocking: ['작업 보류', 'Blocking'],
  subtask: ['하위', 'Subtasks'],
  allIssueKinds: ['모든 유형', 'All types'],
  issue_kind: ['유형', 'Type'],
  area_id: ['작업 영역', 'Work area'],
  manageAreas: ['작업 영역 관리', 'Manage work areas'],
  areaName: ['영역 이름', 'Area name'],
  areaDescription: ['설명', 'Description'],
  assignee_label: ['담당자 이름', 'Assignee label'],
  author: ['작성자 이름', 'Author label'],
  tags: ['태그 (쉼표로 구분)', 'Tags (comma separated)'],
  task_id: ['관련 작업', 'Related task'],
  todo_id: ['관련 할 일', 'Related to-do'],
  document_id: ['관련 문서', 'Related document'],
  answer: ['답변', 'Answer'],
  comment: ['댓글', 'Comment'],
  followUp: ['후속 질문', 'Follow-up question'],
  editMessage: ['메시지 수정', 'Edit message'],
  messageHistory: ['수정 이력', 'Edit history'],
  answerHistory: ['이전 답변', 'Previous answer'],
  publish: ['질의응답 문서로 저장', 'Publish Q&A as a document'],
  published: ['연결된 지식 문서', 'Published document'],
  unscheduled: ['일정 미정', 'Unscheduled'],
  refresh: ['맥락 새로 고침', 'Refresh context'],
  heartbeat: ['세션 연장', 'Extend session'],
  startSnapshot: ['시작 맥락', 'Start snapshot'],
  close: ['작업 중단', 'Abandon run'],
  reason: ['중단 사유', 'Reason for abandoning'],
  pullRequests: ['PR 링크 (한 줄에 하나)', 'Pull request URLs (one per line)'],
  decisions: ['결정 사항', 'Decisions'],
  candidate: ['결정 후보', 'Decision candidates'],
  documents: ['추가 문서', 'Additional documents'],
  addDocument: ['문서 추가', 'Add document'],
  used: ['사용한 출처 ID', 'Used source IDs'],
  misleading: ['오해 소지가 있는 출처 ID', 'Misleading source IDs'],
  missing: ['찾지 못한 지식 (한 줄에 하나)', 'Missing knowledge (one per line)'],
  feedback: ['맥락 피드백', 'Context feedback'],
  cleanup: ['오래된 작업 정리', 'Clean up stale runs'],
  previewCleanup: ['정리 대상 조회', 'Preview cleanup'],
  noStaleRuns: ['정리할 작업이 없습니다', 'No stale runs'],
  applyCleanup: ['표시된 작업 중단', 'Abandon listed runs'],
  lastHeartbeat: ['마지막 활동 신호', 'Last heartbeat'],
} as const;
type Label = keyof typeof labels;
export function useWorkflowLanguage() {
  const { language, known } = useLanguage();
  return (key: string) => Object.hasOwn(labels, key) ? labels[key as Label][language === 'ko' ? 0 : 1] : known(key);
}

export function TodoBoard({ projectId, items, selected, choose, refresh, filter, setFilter, create, view, setView, resolution, setResolution }: {
  projectId: string; items: WorkflowEntry[]; selected?: string; choose: (id: string) => Promise<void>;
  refresh: () => void; filter: string; setFilter: (s: string) => void; create: () => void;
  view: TodoView; setView: (view: TodoView) => void; resolution: string; setResolution: (resolution: string) => void;
}) {
  const w = useWorkflowLanguage();
  const { t, date } = useLanguage();
  const [dragging, setDragging] = useState<string>();
  const [error, setError] = useState('');
  const [stale, setStale] = useState(false);
  const completed = view === 'completed';
  const lanes = completed ? ['completed']
    : view === 'board' ? todoStatuses
    : ['in_progress', 'in_review', 'checklist', 'pending_release', 'not_started', 'idea'];
  const displayed = completed ? items.filter((item) => !resolution || (item.metadata?.resolution ?? 'done') === resolution)
    : stale ? items.filter((item) => item.stale) : items;
  const today = new Date().toISOString().slice(0, 10);
  const day = 86400000;
  const dateNumber = (value: unknown) => typeof value === 'string' ? Date.parse(value) : NaN;
  const [weekOffset, setWeekOffset] = useState(0);
  const timelineStart = Date.parse(today) + (weekOffset * 7 - 7) * day;
  const days = 56;
  const stop = (event: DragEvent) => { if (dragging) event.preventDefault(); };
  const drop = async (event: DragEvent, status: string, before?: WorkflowEntry) => {
    event.preventDefault();
    event.stopPropagation();
    const item = items.find(({ id }) => id === dragging);
    setDragging(undefined);
    if (!item || item.id === before?.id) return;
    setError('');
    try {
      await dispatch('move_todo', { project_id: projectId, id: item.id, revision: item.revision, status: item.status === status ? undefined : status,
        before_id: before?.id, priority: typeof before?.metadata?.priority === 'string' ? before.metadata.priority : before ? 'medium' : undefined });
      refresh();
    } catch (reason) { setError(errorMessage(reason)); }
  };

  return <div className={`workflow-todos workflow-${view}`}>
    <div className="workflow-board-controls">
      <div className="list-heading"><h1>{t('todo')}</h1><button className="button primary compact" onClick={create}>{t('newEntry')}</button></div>
      <div className="segmented">{(['list', 'board', 'timeline', 'completed'] as const).map((mode) => <button key={mode} aria-pressed={view === mode} onClick={() => setView(mode)}>{w(mode)}</button>)}</div>
      <input aria-label={t('filterEntries')} placeholder={t('filterEntries')} value={filter} onChange={(event) => setFilter(event.target.value)} />
      {completed ? <select aria-label={w('resolution')} value={resolution} onChange={(event) => setResolution(event.target.value)}>
        <option value="">{w('allResolutions')}</option>
        <option value="done">{w('done')}</option>
        <option value="dropped">{w('dropped')}</option>
      </select> : <label><input type="checkbox" checked={stale} onChange={(event) => setStale(event.target.checked)} /> {w('staleOnly')}</label>}
      {view === 'timeline' && <div className="workflow-timeline-controls">
        <button className="text-button" aria-label="− 4 weeks" onClick={() => setWeekOffset(weekOffset - 4)}>‹</button>
        <button className="text-button" onClick={() => setWeekOffset(0)}>{date(new Date(timelineStart).toISOString().slice(0, 10))}</button>
        <button className="text-button" aria-label="+ 4 weeks" onClick={() => setWeekOffset(weekOffset + 4)}>›</button>
      </div>}
      <ErrorText error={error} />
    </div>
    <div className="workflow-lanes">
      {lanes.map((status) => {
        const lane = displayed.filter((item) => item.status === status);
        return <section className="workflow-lane" key={status} onDragOver={completed ? undefined : stop} onDrop={completed ? undefined : (event) => void drop(event, status)}>
          <h2>{w(status)} <small>{lane.length}</small></h2>
          {completed && !lane.length && <p className="list-empty">{w('noCompleted')}</p>}
          {lane.map((item) => {
            const metadata = item.metadata ?? {};
            const start = dateNumber(metadata.start_date);
            const end = dateNumber(metadata.due_date);
            const from = Number.isFinite(start) ? start : end;
            const to = Number.isFinite(end) ? end : start;
            const left = Math.max(0, (from - timelineStart) / day);
            const right = Math.min(days, (to - timelineStart) / day + 1);
            return <button type="button" className="workflow-card" key={item.id} aria-current={item.id === selected} draggable={!completed}
              onDragStart={(event) => { event.dataTransfer.setData('text/plain', item.id); event.dataTransfer.effectAllowed = 'move'; setDragging(item.id); }}
              onDragEnd={() => setDragging(undefined)} onDragOver={stop} onDrop={(event) => void drop(event, status, item)} onClick={() => void choose(item.id)}>
              {item.parent_title && <small>↳ {item.parent_title}</small>}
              <strong className={metadata.resolution === 'dropped' ? 'workflow-discarded' : ''}>{item.title}</strong>
              <small>{[w(String(metadata.priority ?? 'medium')), metadata.category, metadata.branch,
                item.stale ? `${w('stale')} · ${item.idle_days}d` : '',
                item.issue_count ? `${w('issue')} ${item.issue_count}` : '',
                item.blocking_issues ? `${w('blocking')} ${item.blocking_issues}` : '',
                item.subtask_count ? `${w('subtask')} ${item.subtasks_completed}/${item.subtask_count}` : '',
                item.open_blocker_count ? `${w('blocked_by')} ${item.open_blocker_count}` : '',
                item.status === 'completed' ? w(String(metadata.resolution ?? 'done')) : '',
                item.status === 'completed' ? metadata.resolution_note : '',
                completed && typeof metadata.completed_at === 'string' ? date(metadata.completed_at) : ''].filter(Boolean).join(' · ')}</small>
              {typeof metadata.progress === 'number' && <progress max={100} value={metadata.progress} aria-label={w('progress')} />}
              {view === 'timeline' && <div className="workflow-timeline-track">
                {right > left ? <span className="workflow-timeline-bar" style={{ left: `${left / days * 100}%`, width: `${(right - left) / days * 100}%` }} />
                  : <small>{Number.isFinite(from) ? String(metadata.start_date || metadata.due_date) : w('unscheduled')}</small>}
              </div>}
            </button>;
          })}
        </section>;
      })}
    </div>
  </div>;
}

type Metadata = Record<string, unknown>;
const text = (value: unknown) => typeof value === 'string' || typeof value === 'number' ? String(value) : '';
const strings = (value: unknown): string[] => Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string') : [];
export const lines = (value: string) => value.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);

export function WorkflowFields({ projectId, entry, kind, values, status, setValues, disabled }: {
  projectId: string; entry?: Entry; kind: 'todo' | 'issue'; values: Metadata; status: string;
  setValues: (values: Metadata) => void; disabled: boolean;
}) {
  const w = useWorkflowLanguage();
  const { t } = useLanguage();
  const todo = kind === 'todo';
  const readTodos = useCallback(() => dispatch('list_todos', { project_id: projectId }), [projectId]);
  const readAreas = useCallback(() => dispatch('list_work_areas', { project_id: projectId }), [projectId]);
  const readTasks = useCallback(() => dispatch('list_entries', { project_id: projectId, kind: 'task' }), [projectId]);
  const readDocs = useCallback(() => dispatch('list_documents', { project_id: projectId }), [projectId]);
  const todos = useResource(readTodos);
  const areas = useResource(readAreas, !todo);
  const tasks = useResource(readTasks, !todo);
  const docs = useResource(readDocs, !todo);
  const [manage, setManage] = useState(false);
  const change = (key: string, value: unknown) => {
    const next = { ...values, [key]: value };
    if (key === 'area_id' && !text(values.assignee_label).trim()) {
      next.assignee_label = areas.value?.find(({ id }) => id === value)?.assignee_label ?? '';
    }
    setValues(next);
  };
  const input = (key: string, type = 'text') => <label className="field"><span>{w(key)}</span><input type={type} min={type === 'number' ? 0 : undefined} max={type === 'number' ? 100 : undefined}
    value={text(values[key])} onChange={(event) => change(key, type === 'number' ? event.target.value === '' ? null : Number(event.target.value) : event.target.value)} /></label>;
  const select = (key: string, list: { id: string; name: string }[], blank = true, fallback = '') => {
    const current = text(values[key]) || fallback;
    return <label className="field"><span>{w(key)}</span><select value={current} onChange={(event) => change(key, event.target.value)}>
      {blank && <option value="">—</option>}
      {current && !list.some(({ id }) => id === current) && <option value={current}>{current}</option>}
      {list.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
    </select></label>;
  };
  const todoOptions = (todos.value ?? []).filter((item) => item.id !== entry?.id).map(({ id, title }) => ({ id, name: title }));
  return <>
    <fieldset className="workflow-fields" disabled={disabled}>
      {todo ? <>
        {select('priority', ['high', 'medium', 'low'].map((id) => ({ id, name: w(id) })), false, 'medium')}
        {input('category')}{input('progress', 'number')}{input('branch')}
        {input('start_date', 'date')}{input('due_date', 'date')}
        {select('parent_id', todoOptions)}
        <label className="field"><span>{w('blocked_by')}</span>
          <select multiple value={strings(values.blocked_by)} onChange={(event) => change('blocked_by', Array.from(event.target.selectedOptions, ({ value }) => value))}>
            {todoOptions.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
          </select>
        </label>
        {status === 'pending_release' && (entry?.metadata?.release_auto === true || values.release_task_id) &&
          <label><input type="checkbox" checked={values.release_auto !== true} onChange={(event) => change('release_auto', !event.target.checked)} /> {w('hold')}</label>}
        {status === 'completed' && <>{select('resolution', ['done', 'dropped'].map((id) => ({ id, name: w(id) })), false, 'done')}
          {values.resolution === 'dropped' && input('resolution_note')}</>}
      </> : <>
        {select('issue_kind', ['question', 'issue'].map((id) => ({ id, name: w(id) })), false, entry ? 'issue' : 'question')}
        {select('area_id', areas.value ?? [])}
        {input('assignee_label')}
        <label className="field"><span>{w('tags')}</span><input value={typeof values.tags === 'string' ? values.tags : strings(values.tags).join(', ')}
          onChange={(event) => change('tags', event.target.value)} /></label>
        {select('todo_id', todoOptions)}
        {select('task_id', (tasks.value ?? []).map(({ id, title }) => ({ id, name: title })))}
        {select('document_id', (docs.value ?? []).map(({ id, title }) => ({ id, name: title })))}
        <label><input type="checkbox" checked={values.blocking === true} onChange={(event) => change('blocking', event.target.checked)} /> {w('blocking')}</label>
        <button className="button secondary compact" type="button" aria-expanded={manage} onClick={() => setManage(!manage)}>{w('manageAreas')}</button>
      </>}
    </fieldset>
    {manage && <AreaManager projectId={projectId} areas={areas.value ?? []} refresh={areas.refresh} />}
    {todo && entry && <small>{t('updated')} {entry.updated_at.slice(0, 10)}</small>}
  </>;
}

function AreaManager({ projectId, areas, refresh }: { projectId: string; areas: WorkArea[]; refresh: () => void }) {
  const w = useWorkflowLanguage();
  const { t } = useLanguage();
  const { confirm } = useActions();
  const [area, setArea] = useState<Partial<WorkArea>>({});
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);
  const apply = async (remove = false) => {
    if (remove && !await confirm({ title: t('delete'), description: area.name, action: t('delete'), danger: true })) return;
    setSaving(true);
    setError('');
    try {
      if (remove && area.id) await dispatch('delete_work_area', { project_id: projectId, id: area.id });
      else await dispatch('set_work_area', { project_id: projectId, ...area, name: area.name ?? '' });
      setArea({});
      refresh();
    } catch (reason) { setError(errorMessage(reason)); } finally { setSaving(false); }
  };
  return <div className="workflow-panel">
    <select aria-label={w('area_id')} value={area.id ?? ''} onChange={(event) => setArea(areas.find(({ id }) => id === event.target.value) ?? {})}>
      <option value="">{t('newEntry')}</option>
      {areas.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
    </select>
    {(['name', 'description', 'assignee_label'] as const).map((key) => <label className="field" key={key}>
      <span>{w(key === 'name' ? 'areaName' : key === 'description' ? 'areaDescription' : key)}</span>
      <input value={area[key] ?? ''} onChange={(event) => setArea({ ...area, [key]: event.target.value })} />
    </label>)}
    <ErrorText error={error} />
    <div className="workflow-actions">
      <button className="button primary compact" disabled={saving || !area.name?.trim()} onClick={() => void apply()}>{t('save')}</button>
      {area.id && <button className="button secondary compact" disabled={saving} onClick={() => void apply(true)}>{t('delete')}</button>}
    </div>
  </div>;
}

export function IssueConversation({ entry, disabled, update, openRelated }: {
  entry: Entry; disabled: boolean; update: (entry: Entry) => void;
  openRelated?: (target: 'documents' | 'task' | 'todo', id: string) => void;
}) {
  const w = useWorkflowLanguage();
  const { date, t } = useLanguage();
  const [body, setBody] = useState('');
  const [author, setAuthor] = useState('');
  const [editing, setEditing] = useState<{ id: string; body: string; revision?: number }>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const record = { project_id: entry.project_id, id: entry.id, revision: entry.revision };
  const metadata = entry.metadata ?? {};
  const question = metadata.issue_kind === 'question';
  const answer = metadata.answer as IssueMessage | undefined;
  const comments = Array.isArray(metadata.comments) ? metadata.comments as IssueMessage[] : [];
  const run = async (operation: () => Promise<Entry>, after?: () => void) => {
    setPending(true);
    setError('');
    try { update(await operation()); after?.(); }
    catch (reason) { setError(errorMessage(reason)); }
    finally { setPending(false); }
  };
  const send = (op: 'answer_issue' | 'comment_issue' | 'follow_up_issue') =>
    run(() => dispatch(op, { ...record, body, assignee_label: author || undefined }), () => setBody(''));
  const message = (value: IssueMessage, label: string) => <article className="workflow-message" key={value.id}>
    <small>{[label, value.author_label, date(value.created_at), value.edited_at && date(value.edited_at)].filter(Boolean).join(' · ')}</small>
    <Markdown body={value.body} />
    {value.history?.length ? <details><summary>{w('messageHistory')}</summary>
      {value.history.map((version, index) => <div key={index}><small>{date(version.replaced_at)}</small><Markdown body={version.body} /></div>)}
    </details> : null}
    {editing?.id === value.id ? <form onSubmit={(event) => {
      event.preventDefault();
      void run(() => dispatch('edit_issue_message', { ...record, revision: editing.revision, message_id: editing.id, body: editing.body }), () => setEditing(undefined));
    }}>
      <textarea aria-label={w('editMessage')} rows={3} value={editing.body} disabled={pending}
        onChange={(event) => setEditing({ ...editing, body: event.target.value })} />
      <div className="workflow-actions">
        <button className="button secondary compact" disabled={disabled || pending || !editing.body.trim()}>{t('save')}</button>
        <button type="button" className="text-button" disabled={pending} onClick={() => setEditing(undefined)}>{t('cancel')}</button>
      </div>
    </form> : value.id && <button className="text-button" disabled={disabled || pending || Boolean(editing)}
      onClick={() => setEditing({ id: value.id, body: value.body, revision: entry.revision })}>{w('editMessage')}</button>}
  </article>;
  return <div className="workflow-panel workflow-conversation">
    <Attachments projectId={entry.project_id} ownerId={entry.id} ownerKind="issue" />
    {answer && message(answer, w('answer'))}
    {comments.map((value) => message(value, w(value.kind === 'answer' ? 'answerHistory' : value.kind === 'follow_up' ? 'followUp' : 'comment')))}
    <div className="workflow-actions">
      {([['knowledge_document_id', 'published', 'documents'], ['document_id', 'document_id', 'documents'],
        ['task_id', 'task_id', 'task'], ['todo_id', 'todo_id', 'todo']] as const).map(([key, label, target]) => {
        const id = text(metadata[key]);
        return id && (openRelated ? <button type="button" className="text-button" key={key}
          onClick={() => openRelated(target, id)}>{w(label)}</button> : <small key={key}>{w(label)} · {id}</small>);
      })}
    </div>
    <label className="field"><span>{w('author')}</span><input value={author} onChange={(event) => setAuthor(event.target.value)} /></label>
    <label className="field"><span>{w('comment')} / {w('followUp')} / {w('answer')}</span><textarea value={body} onChange={(event) => setBody(event.target.value)} rows={3} /></label>
    <ErrorText error={error} />
    <div className="workflow-actions">
      <button className="button secondary compact" disabled={disabled || pending || Boolean(editing) || !body.trim()} onClick={() => void send('comment_issue')}>{w('comment')}</button>
      <button className="button secondary compact" disabled={disabled || pending || Boolean(editing) || !body.trim()} onClick={() => void send('follow_up_issue')}>{w('followUp')}</button>
      {entry.status !== 'closed' && (entry.status !== 'resolved' || question) && <button className="button secondary compact" disabled={disabled || pending || Boolean(editing) || !body.trim()} onClick={() => void send('answer_issue')}>{w('answer')}</button>}
      {entry.status === 'resolved' && answer && !metadata.knowledge_document_id && <button className="button secondary compact" disabled={disabled || pending || Boolean(editing)} onClick={() => void run(() => dispatch('publish_issue_answer', record))}>{w('publish')}</button>}
    </div>
  </div>;
}

export function TaskTodoSelect({ projectId, value, setValue, disabled }: {
  projectId: string; value: string; setValue: (value: string) => void; disabled?: boolean;
}) {
  const w = useWorkflowLanguage();
  const read = useCallback(() => dispatch('list_todos', { project_id: projectId }), [projectId]);
  const todos = useResource(read);
  return <label className="field"><span>{w('todo_id')}</span><select value={value} onChange={(event) => setValue(event.target.value)} disabled={disabled}>
    <option value="">—</option>
    {todos.value?.filter((item) => item.id === value || (item.status !== 'completed' && !item.session_id)).map((item) =>
      <option key={item.id} value={item.id}>{item.title}</option>)}
    {value && !todos.value?.some(({ id }) => id === value) && <option value={value}>{value}</option>}
  </select></label>;
}

export function TaskActions({ task, opened, disabled, update }: { task: TaskEntry; opened: boolean; disabled: boolean; update: (entry: TaskEntry) => void }) {
  const w = useWorkflowLanguage();
  const { t, date } = useLanguage();
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const [reason, setReason] = useState('');
  const [feedbackOpen, setFeedbackOpen] = useState(false);
  const [used, setUsed] = useState(() => task.context_feedback?.used_sources.join('\n') ?? '');
  const [misleading, setMisleading] = useState(() => task.context_feedback?.misleading_sources.join('\n') ?? '');
  const [missing, setMissing] = useState(() => task.context_feedback?.missing_knowledge.join('\n') ?? '');
  const candidates = (task.context as { todos?: { candidates?: WorkflowEntry[] } } | undefined)?.todos?.candidates ?? [];
  const [feedbackSaved, setFeedbackSaved] = useState(false);
  const args = { project_id: task.project_id, id: task.id, revision: task.revision, session_id: task.session_id };
  const run = async (operation: () => Promise<void>) => {
    setError('');
    setPending(true);
    try { await operation(); } catch (error) { setError(errorMessage(error)); } finally { setPending(false); }
  };
  const unavailable = pending || disabled;
  return <div className="workflow-panel">
    {(opened || task.todo_id) && <TaskTodoSelect projectId={task.project_id} value={task.todo_id ?? ''} disabled={unavailable}
      setValue={(todo_id) => { if (opened || !todo_id) void run(async () => update(await dispatch('link_task_todo', { ...args, todo_id }))); }} />}
    {opened && !task.todo_id && candidates.length > 0 && <div>
      <small>{w('relatedTodos')}</small>
      <div className="workflow-actions">{candidates.map(({ id, title }) => <button key={id} className="button secondary compact"
        disabled={unavailable} onClick={() => void run(async () => update(await dispatch('link_task_todo', { ...args, todo_id: id })))}>{title}</button>)}</div>
    </div>}
    {task.heartbeat_at && <small>{w('lastHeartbeat')} · {date(task.heartbeat_at)}</small>}
    {opened && <>
      <div className="workflow-actions">
        <button className="button secondary compact" disabled={unavailable} onClick={() => void run(async () => update(await dispatch('refresh_task_context', args)))}>{w('refresh')}</button>
        {task.todo_id && <button className="button secondary compact" disabled={unavailable} onClick={() => void run(async () => update(await dispatch('heartbeat_task', args)))}>{w('heartbeat')}</button>}
      </div>
      <label className="field"><span>{w('reason')}</span><input value={reason} onChange={(event) => setReason(event.target.value)} /></label>
      <button className="button secondary compact" disabled={unavailable || !reason.trim()} onClick={() => void run(async () => update(await dispatch('close_task_run', { ...args, reason })))}>{w('close')}</button>
    </>}
    {text(task.metadata?.close_reason) && <small>{text(task.metadata?.close_reason)}</small>}
    {task.pull_requests?.length ? <ul className="workflow-task-prs">{task.pull_requests.map(({ url, state }) => <li key={url}>{url} · {state}</li>)}</ul> : null}
    <button className="text-button" aria-expanded={feedbackOpen} onClick={() => setFeedbackOpen(!feedbackOpen)}>{w('feedback')}</button>
    {feedbackOpen && <>
      <label className="field"><span>{w('used')}</span><textarea value={used} onChange={(event) => { setFeedbackSaved(false); setUsed(event.target.value); }} /></label>
      <label className="field"><span>{w('misleading')}</span><textarea value={misleading} onChange={(event) => { setFeedbackSaved(false); setMisleading(event.target.value); }} /></label>
      <label className="field"><span>{w('missing')}</span><textarea value={missing} onChange={(event) => { setFeedbackSaved(false); setMissing(event.target.value); }} /></label>
      <div className="workflow-actions">
        <button className="button secondary compact" disabled={unavailable} onClick={() => void run(async () => {
          await dispatch('record_context_feedback', { ...args, used_sources: lines(used), misleading_sources: lines(misleading), missing_knowledge: lines(missing) });
          setFeedbackSaved(true);
        })}>{t('save')}</button>
        {feedbackSaved && <small>{t('saved')}</small>}
      </div>
    </>}
    <ErrorText error={error} />
  </div>;
}

export function TaskCleanup({ projectId, refresh }: { projectId: string; refresh: () => void }) {
  const w = useWorkflowLanguage();
  const [open, setOpen] = useState(false);
  const [reason, setReason] = useState('');
  const [tasks, setTasks] = useState<TaskEntry[]>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const cleanup = async (apply: boolean) => {
    setPending(true);
    setError('');
    try {
      const result = await dispatch('cleanup_stale_task_runs', {
        project_id: projectId, apply, reason: reason || undefined,
        expected_task_ids: apply ? tasks?.map(({ id }) => id) : undefined,
      });
      setTasks(apply ? undefined : result.tasks);
      if (apply) { setReason(''); refresh(); }
    } catch (error) {
      if (apply) setTasks(undefined);
      setError(errorMessage(error));
    } finally { setPending(false); }
  };
  return <div className="workflow-cleanup">
    <button className="text-button" aria-expanded={open} onClick={() => setOpen(!open)}>{w('cleanup')}</button>
    {open && <div className="workflow-panel">
      <button className="button secondary compact" disabled={pending} onClick={() => void cleanup(false)}>{w('previewCleanup')}</button>
      {tasks?.length ? <>
        <ul>{tasks.map(({ id, title }) => <li key={id}>{title}</li>)}</ul>
        <label className="field"><span>{w('reason')}</span><input value={reason} onChange={(event) => setReason(event.target.value)} /></label>
        <button className="button secondary compact" disabled={pending || !reason.trim()} onClick={() => void cleanup(true)}>{w('applyCleanup')}</button>
      </> : tasks && <small>{w('noStaleRuns')}</small>}
      <ErrorText error={error} />
    </div>}
  </div>;
}
