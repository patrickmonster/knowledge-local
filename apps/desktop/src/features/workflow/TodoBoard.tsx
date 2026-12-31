import { useCallback, useState, type DragEvent } from 'react';
import { ArrowDown, ArrowUp, CalendarDays, ChartNoAxesGantt, Check, CheckCircle2, ChevronDown, ChevronRight, Circle, CircleDashed, CircleDot, CirclePlay, Columns3, FileText, Lightbulb, List, ListChecks, MessageSquare, Pencil, Plus, Search, Square, X } from 'lucide-react';
import type { TodoChats } from './TodoChats';
import { dispatch, errorMessage, type TodoChat } from '../../api';
import { ErrorText, useExternalChanges, useResource } from '../../components/ui';
import { useLanguage } from '../../i18n';
import { useRetrievalLanguage } from '../retrievalApi';
import { todoStatuses, useWorkflowLanguage, type TodoView, type WorkflowEntry as Todo } from './Workflow';
import { TodoTimeline } from './TodoTimeline';
import './todos.css';

const views = { list: List, board: Columns3, timeline: ChartNoAxesGantt, chats: MessageSquare, completed: CheckCircle2 };
const statusIcons = { not_started: CircleDashed, in_progress: CirclePlay, in_review: CircleDot, checklist: Square, pending_release: Circle, idea: Lightbulb, completed: CheckCircle2 };
const category = (item: Todo) => String(item.metadata?.category ?? '');
const priority = (item: Todo) => String(item.metadata?.priority ?? 'medium');
const completedAt = (item: Todo) => String(item.metadata?.completed_at || item.updated_at);
const discarded = (item: Todo) => item.metadata?.resolution === 'dropped';
const shortDate = (value: string, language: string) => {
  const date = new Date(value.length === 10 ? value + 'T00:00:00' : value);
  return Number.isFinite(date.valueOf()) ? date.toLocaleDateString(language, { month: 'short', day: 'numeric' }) : '—';
};

function Priority({ item }: { item: Todo }) {
  const w = useWorkflowLanguage();
  const label = w(priority(item));
  return <span className="todo-priority" data-priority={priority(item)} role="img" aria-label={label} title={label}><i /><i /><i /></span>;
}

function Properties({ item, card = false }: { item: Todo; card?: boolean }) {
  const w = useWorkflowLanguage();
  const { language } = useLanguage();
  const data = item.metadata ?? {};
  const due = String(data.due_date || '');
  return <span className="todo-props">
    {category(item) && <span>{category(item)}</span>}
    {Boolean(item.issue_count) && <span>{w('issue')} {item.issue_count}</span>}
    {Boolean(item.subtask_count) && <span>{w('subtask')} {item.subtasks_completed ?? 0}/{item.subtask_count}</span>}
    {Boolean(item.blocking_issues) && <span className="is-blocked">{w('blocking')} {item.blocking_issues}</span>}
    {Boolean(item.open_blocker_count) && <span className="is-blocked">{w('blocked_by')} {item.open_blocker_count}</span>}
    {item.stale && <span className="is-stale">{w('stale')} {item.idle_days}d</span>}
    {typeof data.progress === 'number' && <span className="todo-progress"><progress aria-label={w('progress')} max={100} value={data.progress} />{data.progress}%</span>}
    {typeof data.branch === 'string' && data.branch && <span title={data.branch}>{data.branch}</span>}
    {item.session_id && <small title={item.session_id}>#{item.session_id.slice(0, 8)}</small>}
    {(due || !card) && <time title={due ? w('due_date') : item.updated_at}>{due && <CalendarDays size={12} />}{shortDate(due || item.updated_at, language)}</time>}
  </span>;
}

function Completed({ items, open, edit }: { edit: (item: Todo) => React.ReactNode; items: Todo[]; open: (id: string) => void }) {
  const w = useWorkflowLanguage();
  const l = useRetrievalLanguage();
  const { t, language } = useLanguage();
  const [ascending, setAscending] = useState(false);
  const ordered = [...items].sort((a, b) => (ascending ? 1 : -1) * completedAt(a).localeCompare(completedAt(b)));
  const Direction = ascending ? ArrowUp : ArrowDown;
  return <div className="todo-archive">
    <div className="todo-table-head"><span><FileText size={14} />{t('title')}</span><span>{w('category')}</span>
      <span>{w('resolution')}</span><span>{w('resolution_note')}</span>
      <button onClick={() => setAscending(!ascending)}>{l('종료일', 'Closed')}<Direction size={13} /></button></div>
    {ordered.map(item => <div className="todo-linked-row" key={item.id}><button className="todo-table-row" onClick={() => open(item.id)}>
      <strong><Priority item={item} /><span className={discarded(item) ? 'is-dropped' : ''}>{item.title}</span></strong>
      <span>{category(item) || '—'}</span><span><em className={discarded(item) ? 'discarded' : ''}>{w(discarded(item) ? 'dropped' : 'done')}</em></span>
      <span>{String(item.metadata?.resolution_note || '—')}</span>
      <time>{new Date(completedAt(item)).toLocaleDateString(language)}</time>
    </button>{edit(item)}</div>)}
    {!ordered.length && <p className="list-empty">{w('noCompleted')}</p>}
  </div>;
}

function RelatedIssues({ projectId, open }: { projectId: string; open: (id: string) => void }) {
  const l = useRetrievalLanguage();
  const w = useWorkflowLanguage();
  const issues = useResource(useCallback(() => dispatch('list_issues', { project_id: projectId, status: 'active' }), [projectId]));
  useExternalChanges(issues.refresh);
  if (!issues.value?.length) return null;
  return <section className="todo-issues">
    <h2>{l('열린 이슈 · 질의', 'Open issues & questions')} <small>{issues.value.length}</small></h2>
    {issues.value.slice(0, 5).map(issue => <button key={issue.id} onClick={() => open(issue.id)}>
      <span>{w(String(issue.metadata?.issue_kind ?? 'issue'))}</span><strong>{issue.title}</strong><small>{issue.body}</small><ChevronRight size={14} />
    </button>)}
  </section>;
}

export function TodoBoard({ chats, projectId, items, choose, refresh, create, view, setView, openIssue }: {
  chats: TodoChats; projectId: string; items: Todo[]; choose: (id: string) => void; refresh: () => void;
  create: (status?: string) => void; view: TodoView; setView: (view: TodoView) => void; openIssue: (id: string) => void;
}) {
  const w = useWorkflowLanguage();
  const l = useRetrievalLanguage();
  const { t } = useLanguage();
  const [dragging, setDragging] = useState<string>();
  const [target, setTarget] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [filter, setFilter] = useState('');
  const [group, setGroup] = useState('');
  const [session, setSession] = useState('');
  const [resolution, setResolution] = useState('');
  const [stale, setStale] = useState<'all' | 'only' | 'hide'>('all');
  const [folds, setFolds] = useState<Record<string, boolean>>({});
  const [trees, setTrees] = useState<Record<string, boolean>>({});
  const board = view === 'board';
  const completed = view === 'completed';
  const categories = [...new Set(items.map(category).filter(Boolean))].sort();
  const sessions = [...new Set(items.flatMap(item => item.session_id ? [item.session_id] : []))];
  const query = filter.toLowerCase().trim();
  const matches = items.filter(item => (!group || category(item) === group) &&
    (!session || (session === 'none' ? !item.session_id : session === item.session_id)) &&
    (!query || [item.title, item.body, w(item.status), category(item), item.metadata?.branch, item.metadata?.resolution_note, item.metadata?.tags]
      .some(value => String(value ?? '').toLowerCase().includes(query))));
  const done = matches.filter(item => item.status === 'completed');
  const visible = completed ? done.filter(item => !resolution || (item.metadata?.resolution ?? 'done') === resolution)
    : matches.filter(item => (view !== 'timeline' || item.status !== 'completed') &&
      (stale === 'all' || (stale === 'only' ? item.stale : !item.stale)));
  const order = board ? todoStatuses : ['in_progress', 'in_review', 'checklist', 'pending_release', 'not_started', 'idea', 'completed'];
  const groups = order.map(status => ({ status, rows: visible.filter(item => item.status === status) }));
  const latest = (id: string) => chats.byTodo.get(id)?.[0];
  const open = (id: string, link = latest(id)) => link && chats.open ? chats.open(link) : choose(id);
  const edit = (item: Todo) => latest(item.id) && <button className="todo-edit" aria-label={t('edit') + ' · ' + item.title}
    title={t('edit')} onClick={() => choose(item.id)}><Pencil size={13} /></button>;
  const changeStatus = async (item: Todo, status: string, before?: Todo) => {
    if (busy || before?.id === item.id) return;
    setBusy(true);
    setError('');
    try {
      await dispatch('move_todo', { project_id: projectId, id: item.id, revision: item.revision,
        status: status === item.status ? undefined : status, before_id: before?.id, priority: before && priority(before) });
      refresh();
    } catch (reason) { setError(errorMessage(reason)); } finally { setBusy(false); }
  };
  const endDrag = () => { setDragging(undefined); setTarget(undefined); };
  const dropZone = (status: string, before?: Todo) => ({
    onDragOver: (event: DragEvent) => {
      if (!dragging) return;
      event.preventDefault(); event.stopPropagation();
      setTarget(before?.id ?? status);
    },
    onDrop: (event: DragEvent) => {
      event.preventDefault(); event.stopPropagation();
      const item = items.find(row => row.id === dragging);
      endDrag();
      if (item) void changeStatus(item, status, before);
    },
  });
  const draggable = (item: Todo) => ({
    draggable: !busy, onDragEnd: endDrag,
    onDragStart: (event: DragEvent) => {
      event.dataTransfer.setData('text/plain', item.id);
      event.dataTransfer.effectAllowed = 'move';
      setDragging(item.id);
    },
    ...dropZone(item.status, item),
  });
  const renderRow = (item: Todo, nested: boolean, hasChildren: boolean, last = false, link = latest(item.id)) => {
    const finished = item.status === 'completed';
    return <div key={item.id} className={`todo-line${nested ? ' child' : ''}${last ? ' last' : ''}`} data-drop={target === item.id} {...(view === 'chats' ? {} : draggable(item))}>
      {hasChildren ? <button className="todo-fold" aria-label={`${w('subtask')} · ${item.title}`} aria-expanded={!trees[item.id]}
        onClick={() => setTrees({ ...trees, [item.id]: !trees[item.id] })}>{trees[item.id] ? <ChevronRight size={13} /> : <ChevronDown size={13} />}</button> : <span className="todo-fold" />}
      <Priority item={item} />
      <input className="todo-check" type="checkbox" checked={finished} disabled={busy}
        aria-label={`${l('완료 상태', 'Completed')} · ${item.title}`} onChange={() => void changeStatus(item, finished ? 'not_started' : 'completed')} />
      <button className="todo-row" title={link && t('aiHistory') + ' · ' + link.title} onClick={() => open(item.id, link)}>
        {link && <MessageSquare size={14} className="todo-linked" aria-label={t('aiHistory')} />}
        {view === 'chats' && <small>{w(item.status)}</small>}
        {!nested && item.parent_title && <small>↳ {item.parent_title}</small>}
        <strong title={item.title} className={discarded(item) ? 'is-dropped' : ''}>{item.title}</strong>
        <Properties item={item} />
      </button>
      {edit(item)}
    </div>;
  };
  const tree = (rows: Todo[]) => {
    const ids = new Set(rows.map(item => item.id));
    const children = new Map<string, Todo[]>();
    const roots: Todo[] = [];
    for (const item of rows) {
      const parent = String(item.metadata?.parent_id ?? '');
      if (!ids.has(parent)) roots.push(item);
      else {
        if (!children.has(parent)) children.set(parent, []);
        children.get(parent)!.push(item);
      }
    }
    return roots.map(item => {
      const kids = children.get(item.id) ?? [];
      return <div key={item.id}>{renderRow(item, false, !!kids.length)}
        {!trees[item.id] && kids.map((child, index) => renderRow(child, true, false, index === kids.length - 1))}</div>;
    });
  };

  const groupedChats = () => {
    const byId = new Map(visible.map(item => [item.id, item]));
    const groups = new Map<string, { item: Todo; link?: TodoChat }[]>();
    for (const link of chats.value ?? []) {
      const item = byId.get(link.todo_id);
      if (!item) continue;
      const rows = groups.get(link.id) ?? [];
      rows.push({ item, link });
      groups.set(link.id, rows);
    }
    const unlinked = visible.filter(item => !latest(item.id));
    if (unlinked.length) groups.set('', unlinked.map(item => ({ item })));
    return <div className="todo-scroll">
      {Array.from(groups, ([id, rows]) => {
        const chat = rows[0].link;
        return <section className="workflow-lane" key={id}>
          <div className="todo-group-head">
            {chat ? <button onClick={() => chats.open?.(chat)}><MessageSquare size={14} /><span>{chat.title}</span><small>{chat.provider}</small></button>
              : <h2>{l('연결된 채팅 없음', 'No linked chat')}</h2>}
            <small>{rows.length}</small>
          </div>
          {rows.map(({ item, link }) => <div key={item.id} data-status={item.status}>{renderRow(item, false, false, false, link)}</div>)}
        </section>;
      })}
      {!visible.length && <p className="list-empty">{t(items.length ? 'noResults' : 'noEntries')}</p>}
    </div>;
  };

  return <main className={`workflow-todos workflow-${view}`}>
    <header className="workflow-board-controls">
      <div className="todo-title"><h1>{l('할 일 보드', 'To-do board')}</h1><span>{visible.length.toLocaleString()}{l('건', ' items')}</span>
        <button className="todo-create" onClick={() => create()}><Plus size={15} />{l('새 할 일', 'New to-do')}</button>
      </div>
      <div className="todo-tools">
        <div className="todo-views">{(Object.keys(views) as TodoView[]).map(mode => {
          const Icon = views[mode];
          return <button key={mode} aria-pressed={view === mode} onClick={() => setView(mode)}>
            <Icon size={15} />{w(mode)}{mode === 'completed' && <small aria-hidden="true">{done.length}</small>}
          </button>;
        })}</div>
        <select value={group} aria-label={w('category')} onChange={event => setGroup(event.target.value)}>
          <option value="">{l('모든 분류', 'All categories')}</option>
          {categories.map(value => <option key={value}>{value}</option>)}
        </select>
        <label className="todo-find"><Search size={14} /><input aria-label={t('filterEntries')} placeholder={l('제목·본문 검색', 'Search title or body')}
          value={filter} onChange={event => setFilter(event.target.value)} />
          {filter && <button onClick={() => setFilter('')} aria-label={t('close')}><X size={13} /></button>}
        </label>
        <select aria-label={l('세션', 'Session')} value={session} onChange={event => setSession(event.target.value)}>
          <option value="">{l('모든 세션', 'All sessions')}</option>
          <option value="none">{l('미할당', 'Unassigned')}</option>
          {sessions.map(id => <option key={id} value={id}>{id.slice(0, 8)}</option>)}
        </select>
        {completed ? <select aria-label={w('resolution')} value={resolution} onChange={event => setResolution(event.target.value)}>
          <option value="">{w('allResolutions')}</option><option value="done">{w('done')}</option><option value="dropped">{w('dropped')}</option>
        </select> : <div className="todo-stale">
          <label><input type="checkbox" checked={stale === 'only'} onChange={event => setStale(event.target.checked ? 'only' : 'all')} />
            {l('14일 넘게 멈춘 것만', 'Stale only')} ({matches.filter(item => item.stale).length})</label>
          <button aria-pressed={stale === 'hide'} onClick={() => setStale(stale === 'hide' ? 'all' : 'hide')}>{stale === 'hide' ? l('다시 표시', 'Show stale') : l('숨기기', 'Hide stale')}</button>
        </div>}
      </div>
      <ErrorText error={error} />
      <ErrorText error={chats.error} onRetry={chats.refresh} />
    </header>
    {view === 'chats' ? groupedChats()
      : completed ? <div className="todo-scroll"><Completed items={visible} open={open} edit={edit} /></div>
      : view === 'timeline' ? <TodoTimeline items={visible} open={open} edit={edit} />
      : <div className="todo-scroll">
        <div className="workflow-lanes">
          {groups.map(({ status, rows }) => {
            const Icon = statusIcons[status as keyof typeof statusIcons];
            const folded = !board && (folds[status] ?? (status === 'completed' && !query));
            if (!board && !rows.length) return null;
            return <section className="workflow-lane" data-status={status} data-drop={target === status} key={status} {...dropZone(status)}>
              <div className="todo-group-head">
                {board ? <h2><Icon size={13} />{w(status)}</h2> :
                  <button aria-label={`${w(status)} · ${rows.length}`} aria-expanded={!folded} onClick={() => setFolds({ ...folds, [status]: !folded })}>
                    {folded ? <ChevronRight size={13} /> : <ChevronDown size={13} />}<Icon size={13} />{w(status)}
                  </button>}
                <small>{rows.length}</small>
                <button className="todo-lane-add" aria-label={`${w(status)} · ${l('새 할 일', 'New to-do')}`} onClick={() => create(status)}><Plus size={15} /></button>
              </div>
              {board ? <>
                {rows.map(item => <div className="todo-linked-row" key={item.id}><button className="workflow-card" data-drop={target === item.id}
                  title={latest(item.id)?.title} onClick={() => open(item.id)} {...draggable(item)}>
                  {item.parent_title && <small>↳ {item.parent_title}</small>}
                  <strong>{latest(item.id) && <MessageSquare size={14} className="todo-linked" aria-label={t('aiHistory')} />}<Priority item={item} /><span className={discarded(item) ? 'is-dropped' : ''}>{item.title}</span></strong>
                  <Properties item={item} card />
                  {item.status === 'completed' && <small><Check size={12} /> {w(discarded(item) ? 'dropped' : 'done')} {String(item.metadata?.resolution_note ?? '')}</small>}
                </button>{edit(item)}</div>)}
                <button className="todo-add-card" onClick={() => create(status)}><Plus size={15} />{l('새 할 일', 'New to-do')}</button>
              </> : !folded && tree(rows)}
            </section>;
          })}
        </div>
        {!board && !visible.length && <div className="todo-empty"><ListChecks size={26} />{t(items.length ? 'noResults' : 'noEntries')}</div>}
        {!board && <RelatedIssues projectId={projectId} open={openIssue} />}
      </div>}
  </main>;
}
