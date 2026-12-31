import { useTabSession } from '../tabSession';
import { useCallback, useContext, useDeferredValue, useEffect, useId, useRef, useState } from 'react';
import { ArchiveRestore, ChevronDown, FileText, History, Link2, ListFilter, PanelRight, Pencil, Plus, Star, Trash2 } from 'lucide-react';
import { diffLines } from 'diff';
import { dispatch, errorMessage, type DocumentVersion, type KnowledgeDocument } from '../api';
import { Empty, ErrorText, Filter, Loading, Markdown, Modal, useActions, useDirty, useExternalChanges, usePages, useResource, useWorkspaceKey } from '../components/ui';
import { useLanguage } from '../i18n';
import { Attachments } from './Attachments';
import { DesignMarkdown } from './DesignPreview';
import { KnowledgeDesk, RecheckPanel, WikiSections } from './DocumentKnowledge';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import type { DecisionSuggestion, Relation } from './knowledgeApi';
import { MenuEntry, PropertyInput } from './MenuCapture';
import { Schedule } from './Schedule';
import { datedBody, scheduleConfig, viewGroups } from './scheduleModel';
import { ViewTabs } from './MenuViews';
import { MenuRows } from './MenuView';
import { scheduled, selectDefault, viewConfigs, type MenuLayout, MenusContext, menuBody, menuKind, setProperty, splitBody, type CustomMenu } from '../menus';

const kinds = ['note', 'overview', 'brief', 'planning', 'architecture', 'specification', 'decision', 'history', 'troubleshooting', 'guide', 'wiki', 'glossary', 'artifact', 'issue', 'memory', 'api', 'database', 'meeting'];
const statuses = ['draft', 'active', 'deprecated', 'archived'];
type Folder = 'all' | 'favorites' | 'trash';
type EditorMode = 'edit' | 'preview' | 'split';
type Draft = Pick<KnowledgeDocument, 'title' | 'body' | 'kind' | 'status'> & { tags: string; favorite: boolean; author: string; area: string; topic: string };

function newDraft(wiki: boolean, menu?: CustomMenu): Draft {
  if (menu) return { title: '', body: menuBody(menu), kind: menuKind(menu), status: 'active', tags: '', favorite: false, author: '', area: '', topic: '' };
  return { title: '', body: '', kind: wiki ? 'wiki' : 'note', status: 'draft', tags: '', favorite: false, author: '', area: '', topic: '' };
}

function toDraft(document: KnowledgeDocument): Draft {
  return { title: document.title, body: document.body ?? '', kind: document.kind, status: document.status ?? 'active', tags: (document.tags ?? []).join(', '), favorite: Boolean(document.favorite),
    author: String(document.metadata?.author ?? ''), area: String(document.metadata?.area_id ?? ''), topic: String(document.metadata?.key ?? document.metadata?.topic ?? '') };
}

function normalizeTags(value: string): string[] {
  return [...new Set(value.split(',').map((tag) => tag.trim()).filter(Boolean))];
}

export function Documents({ projectId, wiki = false, menu: source, openId, saveMenu, openRelated }: {
  projectId: string; wiki?: boolean; menu?: CustomMenu; openId?: string; saveMenu?: (value: CustomMenu) => Promise<void>;
  openRelated?: (kind: 'task' | 'todo', id: string) => void;
}) {
  const [selectedView, setSelectedView] = useState<{ base?: MenuLayout; layout: MenuLayout }>();
  const [initialBody, setInitialBody] = useState<string>();
  const views = source && viewConfigs(source);
  const layout = selectedView && selectedView.base === source?.layout && views?.[selectedView.layout]
    ? selectedView.layout : source?.layout ?? 'list';
  const menu = source && { ...source, layout, layoutConfig: views?.[layout] };
  const config = menu?.layoutConfig ?? {};
  const timeline = scheduled(layout);
  const mapping = scheduleConfig(menu?.fields ?? [], config);
  const readOnly = timeline && config.editable === false;
  const { t, date, known } = useLanguage();
  const { confirm } = useActions();
  const text = useKnowledgeLanguage();
  const [suggestions, setSuggestions] = useState<DecisionSuggestion[]>([]);
  const [reviewRevision, setReviewRevision] = useState(0);
  const [initialArea, setInitialArea] = useState('');
  const [desk, setDesk] = useState<'review' | 'ddl' | 'due'>();
  const [filters, setFilters] = useState({ author: '', area: '', topic: '', since: '', until: '', status: '' });
  const readDue = useCallback(() => dispatch('list_due_rechecks', { project_id: projectId }), [projectId]);
  const due = useResource(readDue);
  const pendingReviews = useResource(useCallback(() => dispatch('count_pending_reviews', { project_id: projectId }), [projectId]));
  const refreshDue = useRef(due.refresh);
  useEffect(() => { refreshDue.current = due.refresh; }, [due.refresh]);
  useEffect(() => {
    const timer = window.setInterval(() => refreshDue.current(), 60_000);
    return () => window.clearInterval(timer);
  }, []);
  const menuFilter = menu && menuKind(menu);
  const [folder, setFolder] = useState<Folder>('all');
  const [filter, setFilter] = useState('');
  const query = useDeferredValue(filter.trim());
  const [tagFilter, setTagFilter] = useState('');
  const [skipId, setSkipId] = useState<string>();
  const [selection, setSelection] = useState<string | null>(openId ?? null);
  const session = useTabSession();
  useEffect(() => {
    session?.remember({ record: selection && selection !== 'new' && folder !== 'trash' ? selection : undefined });
  }, [session, selection, folder]);
  const [mobileEditor, setMobileEditor] = useState(Boolean(openId));
  const [details, setDetails] = useState(() => window.innerWidth > 1040 || (window.innerWidth > 750 && window.innerWidth <= 900));
  const [width, setWidth] = useState(280);
  const read = useCallback((offset: number, limit: number) => dispatch('list_documents', {
    project_id: projectId, trash: folder === 'trash', favorite: folder === 'favorites', query: query || undefined,
    literal: !wiki, author: filters.author.trim() || undefined, area_id: filters.area.trim() || undefined,
    updated_since: filters.since || undefined, updated_until: filters.until || undefined,
    status: folder === 'trash' ? undefined : filters.status || undefined, kind: menuFilter ?? (wiki ? 'wiki' : undefined), tag: tagFilter || undefined, offset, limit,
  }), [folder, menuFilter, projectId, query, tagFilter, wiki, filters]);
  const documents = usePages(read, menu ? 500 : 100);
  useEffect(() => {
    if (source && documents.more && !documents.loading && !documents.error) void documents.loadMore();
  }, [source, documents]);
  const readTags = useCallback(() => dispatch('list_tags', { project_id: projectId }), [projectId]);
  const loadedTags = useResource(readTags);
  useExternalChanges(() => { documents.refresh(); loadedTags.refresh(); due.refresh(); pendingReviews.refresh(); });
  const available = documents.value.filter(item => item.id !== skipId);
  const grouped = menu && folder !== 'trash' ? viewGroups(available, config) : undefined;
  const shown = grouped ? [...grouped.values()].flat() : available;
  const scheduleStatuses = mapping.statusField && menu ? [...new Set(available.map(item =>
    new Map(splitBody(item.body).properties).get(mapping.statusField!)).filter((s): s is string => !!s))] : [];
  const tags = loadedTags.value?.map((item) => item.tag) ?? [];
  const screen = menu && menu.layout && menu.layout !== 'list';
  const editorId = selection ?? (!screen && !documents.loading ? shown[0]?.id : undefined);
  useEffect(() => { if (!selection && editorId) setSelection(editorId); }, [editorId, selection]);
  const [changes, setChanges] = useState(false);
  const [captureDirty, setCaptureDirty] = useState(false);
  useDirty(changes || captureDirty);
  const choose = async (id: string | null, area = '') => {
    if (id === editorId && (id !== 'new' || area === initialArea)) {
      setMobileEditor(true);
      return;
    }
    if (changes && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setSuggestions([]);
    if (id === 'new') setInitialArea(area);
    setSelection(id);
    setChanges(false);
    setMobileEditor(Boolean(id));
  };
  const browse = async (next: Folder) => {
    if (next === folder) return;
    if ((changes || captureDirty) && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setChanges(false);
    setSelection(null);
    setMobileEditor(false);
    setTagFilter('');
    setSkipId(undefined);
    setFolder(next);
  };
  const create = () => { setInitialBody(undefined); void choose('new'); };
  useWorkspaceKey('n', create, folder !== 'trash' && !readOnly);
  const changeView = async (next: MenuLayout) => {
    if (next === layout) return;
    if (changes && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setSelection(null);
    setMobileEditor(false);
    setChanges(false);
    setSelectedView({ base: source?.layout, layout: next });
  };
  const widthStyle = { '--list-width': `${width}px` } as React.CSSProperties;
  const resize = (value: number) => setWidth(Math.max(220, Math.min(400, value)));
  const endEditor = () => {
    setSkipId(editorId);
    setSelection(null);
    setMobileEditor(false);
    setChanges(false);
    documents.refresh();
    loadedTags.refresh();
    pendingReviews.refresh();
  };
  const groups = new Map<string, KnowledgeDocument[]>();
  const unassigned = text('No area', '영역 없음');
  for (const doc of shown) {
    const area = wiki ? String(doc.metadata?.area_id ?? '') : '';
    const group = groups.get(area) ?? [];
    group.push(doc);
    groups.set(area, group);
  }
  if (grouped && config.groupField) {
    groups.clear();
    for (const [label, rows] of grouped) groups.set(label || text('Unassigned', '미지정'), rows);
  }
  const showEditor = mobileEditor || (screen && changes);
  return <section className={`records ${timeline ? 'schedule-screen' : ''} ${screen ? 'menu-screen' : ''} ${showEditor ? 'mobile-editor' : ''}`} style={widthStyle}>
    <div className="record-list">
      <div className="list-head">
        <div className="list-heading"><div><h1>{menu?.name ?? t(wiki ? 'wiki' : 'documents')}</h1><p>{shown.length.toLocaleString()} {t('matching')}</p></div>
          {folder !== 'trash' && !timeline && <button className="icon-button accent-button" title={t('newDocument')} aria-label={t('newDocument')} onClick={create}><Plus size={19} /></button>}
        </div>
        {source && saveMenu && <ViewTabs menu={source} active={layout} select={next => void changeView(next)} save={saveMenu} statuses={scheduleStatuses} />}
        <Filter value={filter} onChange={setFilter} label={t('filterDocuments')} icon={ListFilter} />
        <div className="list-tabs" role="group" aria-label={t('list')}>
          {(['all', 'favorites', 'trash'] as const).map((item) => <button key={item} aria-pressed={folder === item} onClick={() => void browse(item)}>{t(item)}</button>)}
        </div>
        <div className="knowledge-actions">
          <button className="text-button" onClick={() => setDesk('review')}>{text('Review queue', '검토 대기')}{typeof pendingReviews.value === 'number' && <span className="chip">{pendingReviews.value}</span>}</button>
          <button className="text-button" onClick={() => setDesk('ddl')}>{text('DDL explorer', 'DDL 탐색기')}</button>
          <button className="text-button" onClick={() => setDesk('due')}>{text('Due rechecks', '재확인')}{due.value?.length ? ` (${due.value.length})` : ''}</button>
        </div>
        <details><summary>{text('Document filters', '문서 필터')}</summary>
          {([['author', text('Author', '작성자')], ['area', text('Area', '작업 영역')],
            ['since', text('Updated from', '수정 시작일')], ['until', text('Updated through', '수정 종료일')]] as const).map(([key, label]) =>
            <label className="field" key={key}><span>{label}</span><input type={key === 'since' || key === 'until' ? 'date' : 'text'}
              value={filters[key]} onChange={(event) => setFilters({ ...filters, [key]: event.target.value })} /></label>)}
          <label className="field"><span>{t('status')}</span><select value={filters.status} onChange={(event) => setFilters({ ...filters, status: event.target.value })}>
            <option value="">{t('all')}</option>{statuses.map((status) => <option key={status} value={status}>{known(status)}</option>)}
          </select></label>
        </details>
        {tags.length > 0 && folder !== 'trash' && <label className="list-select"><span>{t('tags')}</span>
          <select value={tagFilter} onChange={(event) => setTagFilter(event.target.value)} aria-label={t('tags')}>
            <option value="">{t('all')}</option>{tags.map((tag) => <option key={tag}>{tag}</option>)}
          </select></label>}
      </div>
      <div className="list-body">
        {menu && folder === 'all' &&
          <MenuEntry key={menu.id} menu={menu} rows={shown} projectId={projectId} refresh={documents.refresh} dirty={setCaptureDirty} />}
        {menu && (!screen || timeline) && captureDirty && <p className="config-hint">{text(
          'Your draft is kept in this tab. Switch back to the entry layout to continue.',
          '이 탭에 입력한 기록이 남아 있습니다. 이전 화면 구성으로 바꾸면 이어서 작성할 수 있습니다.')}</p>}
        {documents.error && <ErrorText error={documents.error} onRetry={documents.refresh} />}
        {documents.loading && <Loading />}
        {(!timeline || folder === 'trash') && !documents.loading && !documents.error && shown.length === 0 && <p className="list-empty">{t(folder === 'trash' ? 'trashEmpty' : filter || tagFilter ? 'noResults' : 'noDocuments')}</p>}
        {menu && timeline && folder !== 'trash' ? <Schedule key={layout + config.defaultZoom} menu={menu} items={shown}
          open={id => void choose(id)} related={openRelated}
          create={folder === 'all' ? (start, end) => {
            setInitialBody(datedBody(menuBody(menu), mapping, start, end));
            void choose('new');
          } : undefined}
          update={async (id, start, end) => {
            const row = shown.find(item => item.id === id);
            if (!row) throw new Error(t('revisionConflict'));
            const { revision, title, tags, status, favorite, metadata, kind } = row;
            try {
              await dispatch('save_document', { project_id: projectId, id, revision, title, tags, status, favorite, metadata, kind,
                body: datedBody(row.body, mapping, start, end) });
            } finally { documents.refresh(); }
          }}
          reorder={source && saveMenu && views && folder === 'all' && !filter && !tagFilter && !config.filterValue ? async order => {
            const other = config.order?.filter(id => !order.includes(id)) ?? [];
            await saveMenu({ ...source, ...selectDefault({ ...views, [layout]: { ...config, order: [...order, ...other] } }, source.layout ?? 'list') });
          } : undefined} />
          : screen && menu ? [...groups].map(([area, rows]) => <div key={area}>
            {area && <h3 className="knowledge-group">{area}</h3>}
            <MenuRows menu={folder === 'trash' ? { ...menu, layout: 'table' } : menu} items={rows} open={id => void choose(id)} />
          </div>) : [...groups].map(([area, rows]) => <div key={area}>
          {menu && area && <div className="knowledge-group">{area}</div>}
          {wiki && <div className="knowledge-group">{area || unassigned}{folder !== 'trash' && <button className="text-button" onClick={() => void choose('new', area)}>{text('New article', '글 쓰기')}</button>}</div>}
          {rows.map((document) => <button key={document.id} className="record-row" aria-current={editorId === document.id ? 'true' : undefined} onClick={() => void choose(document.id)}>
          <FileText size={17} className="record-icon" />
          <span className="record-row-content"><strong>{document.title}</strong><small>{(menu && splitBody(document.body ?? '').properties.map(([, value]) => value).filter(Boolean).slice(0, 2).join(' · ')) || known(document.kind)} · {date(document.updated_at)}</small></span>
          {document.favorite && <Star size={13} className="favorite-icon" fill="currentColor" />}
        </button>)}</div>)}
        {!menu && documents.more && <button className="text-button load-more" disabled={documents.loading} onClick={() => void documents.loadMore()}>{t('loadMore')}</button>}
      </div>
    </div>
    <div className="list-resizer" role="separator" tabIndex={0} aria-orientation="vertical" aria-label={t('resizeList')}
      aria-valuemin={220} aria-valuemax={400} aria-valuenow={width}
      onKeyDown={(event) => {
        if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
          event.preventDefault();
          resize(width + (event.key === 'ArrowRight' ? 12 : -12));
        }
      }}
      onPointerDown={(event) => { event.currentTarget.setPointerCapture(event.pointerId); }}
      onPointerMove={(event) => { if (event.currentTarget.hasPointerCapture(event.pointerId)) resize(event.clientX - event.currentTarget.parentElement!.getBoundingClientRect().left); }} />
    {screen && !showEditor ? null : editorId ? <DocumentEditor key={`${folder}:${editorId}:${editorId === 'new' ? initialArea : ''}`} reviewRevision={reviewRevision} initialArea={initialArea} initialBody={initialBody} readOnly={readOnly} projectId={projectId} id={editorId} wiki={wiki} menu={menu} trash={folder === 'trash'}
      documents={shown} suggestions={suggestions} details={details} toggleDetails={() => setDetails(!details)} setChanges={setChanges}
      back={() => screen ? void choose(null) : setMobileEditor(false)} open={(id) => void choose(id)}
      updated={(document) => {
        if (document.similar_decisions) setSuggestions(document.similar_decisions);
        setSelection(document.id);
        documents.refresh();
        loadedTags.refresh();
        pendingReviews.refresh();
      }}
      removed={endEditor} /> : <Empty icon={FileText} title={t('noSelection')} description={t('noSelectionHint')}
        action={folder !== 'trash' && <button className="button secondary" onClick={create}><Plus size={16} />{t('newDocument')}</button>} />}
    {desk && <KnowledgeDesk projectId={projectId} screen={desk} onReview={() => { documents.refresh(); pendingReviews.refresh(); setReviewRevision((value) => value + 1); }} close={() => { setDesk(undefined); documents.refresh(); due.refresh(); }}
      open={(id) => { setDesk(undefined); void choose(id); }} />}
    <span className="visually-hidden" role="status">{changes ? t('dirty') : ''}</span>
  </section>;
}

function DocumentEditor({ projectId, id, wiki, menu, initialArea, initialBody, readOnly, reviewRevision, trash, documents, suggestions, details, toggleDetails, setChanges, back, open, updated, removed }: {
  projectId: string; id: string; wiki: boolean; menu?: CustomMenu; initialArea: string; initialBody?: string; readOnly: boolean; reviewRevision: number; trash: boolean; documents: KnowledgeDocument[]; suggestions: DecisionSuggestion[]; details: boolean;
  toggleDetails: () => void; setChanges: (value: boolean) => void; back: () => void; open: (id: string) => void;
  updated: (document: KnowledgeDocument) => void; removed: () => void;
}) {
  const { t, known, date } = useLanguage();
  const { notice, confirm, reportDocument } = useActions();
  const text = useKnowledgeLanguage();
  const [relation, setRelation] = useState<Relation>('related');
  const [template, setTemplate] = useState('');
  const readTemplates = useCallback(() => dispatch('get_document_templates', { project_id: projectId }), [projectId]);
  const templates = useResource(readTemplates, id === 'new' && !menu);
  const [current, setCurrent] = useState<KnowledgeDocument>();
  const [draft, setDraft] = useState(() => ({ ...newDraft(wiki, menu), area: initialArea,
    ...(id === 'new' && initialBody && { body: initialBody }) }));
  const menus = useContext(MenusContext);
  // 전체 문서 목록에서 연 메뉴 항목에도 같은 입력 필드를 보여준다.
  const itemMenu = menus.find((item) => menuKind(item) === draft.kind);
  const titleBinding = menu && scheduled(menu.layout) ? scheduleConfig(menu.fields, menu.layoutConfig).titleField : undefined;
  const parts = itemMenu ? splitBody(draft.body) : { properties: [], content: draft.body };
  const [sectionDirty, setSectionDirty] = useState(false);
  const [mode, setMode] = useState<EditorMode>(id === 'new' ? 'edit' : 'preview');
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const [history, setHistory] = useState(false);
  const [linkTarget, setLinkTarget] = useState('');
  const title = useRef<HTMLInputElement>(null);
  const titleId = useId();
  const read = useCallback(() => dispatch('get_document', { project_id: projectId, id }), [projectId, id]);
  const document = useResource(read, id !== 'new');
  const readLinks = useCallback(() => dispatch('get_document_links', { project_id: projectId, id }), [projectId, id]);
  const links = useResource(readLinks, id !== 'new' && !trash);
  const dirty = JSON.stringify(draft) !== JSON.stringify(current ? toDraft(current) : { ...newDraft(wiki, menu), area: initialArea });
  useEffect(() => {
    // Edits or a save can start while a background read is in flight.
    const incoming = document.value;
    if (!incoming || dirty || sectionDirty || pending || (current && incoming.revision <= current.revision)) return;
    setCurrent(incoming);
    setDraft(toDraft(incoming));
  }, [document.value, current, dirty, sectionDirty, pending]);
  const tabTitle = current?.title || (id === 'new' ? t('newDocument') : undefined);
  useEffect(() => {
    if (!reportDocument) return;
    reportDocument(trash || id === 'new' ? undefined : id, tabTitle);
    return () => reportDocument();
  }, [id, reportDocument, tabTitle, trash]);
  useEffect(() => { setChanges(dirty || sectionDirty); }, [dirty, sectionDirty, setChanges]);
  useEffect(() => { if (id === 'new') title.current?.focus(); }, [id]);

  const save = async () => {
    if (pending || trash || readOnly || !draft.title.trim() || (!dirty && current)) return;
    setPending(true);
    setError('');
    try {
      const { author, area, topic, ...fields } = draft;
      const saved = await dispatch(template && !current ? 'create_templated_document' : 'save_document', {
        project_id: projectId, id: current?.id, revision: current?.revision, ...fields,
        metadata: { ...current?.metadata, ...(author || current?.metadata?.author ? { author } : {}),
          ...(area || current?.metadata?.area_id ? { area_id: area } : {}),
          ...(draft.kind === 'decision' ? { key: topic.trim(), topic: topic.trim() } : {}) },
        title: draft.title.trim(), tags: normalizeTags(draft.tags),
      });
      if (saved.similar_decisions?.length) notice(text(
        `Similar decisions: ${saved.similar_decisions.map((item) => item.title).join(', ')}`,
        `비슷한 결정: ${saved.similar_decisions.map((item) => item.title).join(', ')}`));
      setCurrent(saved);
      setDraft(toDraft(saved));
      setChanges(false);
      updated(saved);
      if (current) links.refresh();
      notice(t('saved'));
    } catch (reason) {
      const message = errorMessage(reason);
      setError(/revision|conflict|동시|버전/i.test(message) ? t('revisionConflict') : message);
    } finally {
      setPending(false);
    }
  };
  useWorkspaceKey('s', () => void save());
  // 편집 중인 내용이 있으면 덮어쓰지 않는다. 저장할 때 버전 충돌로 알린다.
  const { refresh: refreshDocument } = document;
  const seenReview = useRef(reviewRevision);
  useEffect(() => {
    if (seenReview.current === reviewRevision) return;
    seenReview.current = reviewRevision;
    if (!dirty && !sectionDirty && id !== 'new') refreshDocument();
  }, [reviewRevision, dirty, sectionDirty, id, refreshDocument]);
  useExternalChanges(() => { if (id !== 'new' && !dirty && !sectionDirty) { document.refresh(); if (!trash) links.refresh(); } });

  const changeMode = async (view: EditorMode) => {
    if (view !== mode && sectionDirty && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setMode(view);
  };
  const change = (patch: Partial<Draft>) => {
    setDraft((value) => ({ ...value, ...patch }));
    setChanges(true);
  };
  // 본문 편집기는 front matter를 제외한 내용만 다룬다.
  const changeContent = (content: string) => change({ body: draft.body.slice(0, draft.body.length - parts.content.length) + content });
  const setFavorite = () => {
    change({ favorite: !draft.favorite });
    if (mode === 'preview') setMode('edit');
  };
  const remove = async () => {
    if (!current || !await confirm({ title: t('documentDelete'), description: current.title, action: t('delete'), danger: true })) return;
    setPending(true);
    try {
      await dispatch('delete_document', { project_id: projectId, id, revision: current.revision });
      removed();
      notice(t('deleted'));
    } catch (reason) { setError(errorMessage(reason)); } finally { setPending(false); }
  };
  const restore = async () => {
    setPending(true);
    try {
      await dispatch('restore_document', { project_id: projectId, id, revision: current?.revision });
      removed();
      notice(t('restored'));
    } catch (reason) { setError(errorMessage(reason)); } finally { setPending(false); }
  };
  const purge = async () => {
    if (!current || !await confirm({ title: t('documentPurge'), description: current.title, action: t('purge'), danger: true })) return;
    setPending(true);
    try {
      await dispatch('purge_document', { project_id: projectId, id, revision: current.revision });
      removed();
      notice(t('deleted'));
    } catch (reason) { setError(errorMessage(reason)); } finally { setPending(false); }
  };
  const reload = async () => {
    if (pending) return;
    if (dirty && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setPending(true);
    try {
      const latest = await read();
      setCurrent(latest);
      setDraft(toDraft(latest));
      setError('');
      if (!trash) links.refresh();
    } catch (reason) { notice(errorMessage(reason), true); }
    finally { setPending(false); }
  };
  const updateLink = async (targetId: string, remove = false) => {
    if (!targetId || pending) return;
    setPending(true);
    setError('');
    try {
      await dispatch(remove ? 'unlink_documents' : 'link_documents', { project_id: projectId, id, target_id: targetId, ...(remove ? {} : { relation }) });
      setLinkTarget('');
      links.refresh();
    } catch (reason) { setError(errorMessage(reason)); } finally { setPending(false); }
  };

  if (id !== 'new' && !current) return <div className="record-loading">
    <button className="text-button mobile-back" onClick={back}>‹ {t('back')}</button>
    {document.error ? <ErrorText error={document.error} onRetry={document.refresh} /> : <Loading />}
  </div>;
  return <div className={`document-workspace ${details && !readOnly ? 'with-details' : ''}`}>
    <div className="document-editor">
      <header className="editor-toolbar">
        <button className="text-button mobile-back" onClick={back}>‹ {t('back')}</button>
        {readOnly && !trash ? null : trash ? <span className="chip neutral">{t('trash')}</span> : <div className="segmented" role="group" aria-label={t('body')}>
          {(['edit', 'preview', 'split'] as const).map((view) => <button aria-pressed={mode === view} key={view} onClick={() => void changeMode(view)}>{t(view)}</button>)}
        </div>}
        <div className="toolbar-actions">
          {current && !trash && !readOnly && <>
            <button className={`icon-button ${draft.favorite ? 'is-favorite' : ''}`} disabled={pending || sectionDirty} title={t('favorites')} aria-label={t('favorites')} aria-pressed={draft.favorite} onClick={setFavorite}><Star size={17} fill={draft.favorite ? 'currentColor' : 'none'} /></button>
            <button className="icon-button" title={t('revisionHistory')} aria-label={t('revisionHistory')} onClick={() => setHistory(true)}><History size={17} /></button>
            <button className="icon-button" disabled={pending || sectionDirty} title={t('delete')} aria-label={t('delete')} onClick={() => void remove()}><Trash2 size={17} /></button>
          </>}
          {!readOnly && !trash && <button className="icon-button detail-toggle" aria-label={t('showDetails')} aria-pressed={details} title={t('showDetails')} onClick={toggleDetails}><PanelRight size={17} /></button>}
          {readOnly && !trash ? null : trash ? <><button className="button danger compact" disabled={pending} onClick={() => void purge()}><Trash2 size={15} />{t('purge')}</button>
            <button className="button primary compact" disabled={pending} onClick={() => void restore()}><ArchiveRestore size={16} />{t('restore')}</button></>
            : <button className="button primary compact" disabled={pending || !draft.title.trim() || (!dirty && Boolean(current))} onClick={() => void save()}>{pending ? t('saving') : t('save')}</button>}
        </div>
      </header>
      <div className="editor-scroll">
        <div className="document-sheet">
          {error && <ErrorText error={error} />}
          {error === t('revisionConflict') && <button className="text-button" onClick={() => void reload()}>{t('reload')}</button>}
          {document.error && current && <ErrorText error={document.error} onRetry={document.refresh} />}
          {suggestions.length > 0 && <div className="knowledge-panel">{text('Similar decisions', '비슷한 결정')}
            {suggestions.map((item) => <div key={item.id}>
              {item.reason === 'possible_conflict' && <small>{text('Possible conflict', '충돌 후보')} · </small>}
              {item.kind === 'entry' ? item.title : <button className="text-button" onClick={() => open(item.id)}>{item.title}</button>}
            </div>)}</div>}
          {!current && !menu && mode !== 'preview' && templates.value && <label className="field">
            <span>{text('Standard template', '표준 양식')}</span><select value={template} onChange={async (event) => {
              const value = event.target.value;
              const picked = templates.value?.find((row) => row.kind === value);
              if (picked && draft.body.trim() && !await confirm({ title: text('Replace current body with the template?', '현재 본문을 양식으로 바꿀까요?'), action: text('Use template', '양식 사용') })) return;
              setTemplate(value);
              if (picked) change({ body: picked.body, kind: picked.kind, status: 'draft' });
            }}>
              <option value="">{text('Blank document', '빈 문서')}</option>
              {templates.value.filter((row) => !wiki || row.kind === 'wiki').map((row) => <option key={row.kind} value={row.kind}>{known(row.kind)}</option>)}
            </select>
          </label>}
          <div className="document-kicker"><FileText size={15} />{known(draft.kind)}{current && <span className="muted">v{current.revision}</span>}</div>
          {mode === 'preview' || trash ? <h1 className="document-title">{draft.title || t('untitled')}</h1>
            : <><label className="visually-hidden" htmlFor={titleId}>{t('title')}</label><input className="document-title title-input" id={titleId}
              ref={title} value={draft.title} placeholder={t('untitled')} onChange={(event) => {
                const title = event.target.value;
                const linked = parts.properties.find(([key]) => key === titleBinding)?.[1];
                change({ title, ...(titleBinding && (!linked || linked === draft.title) && { body: setProperty(draft.body, titleBinding, title) }) });
              }} disabled={pending} /></>}
          {current && <p className="document-date">{t('updated')} {date(current.updated_at)}{dirty && <span className="dirty-dot" title={t('dirty')} />}</p>}
          {trash || readOnly || mode === 'preview' ? <>
            {parts.properties.length > 0 && <dl className="properties">{parts.properties.map(([name, value], index) =>
              <div key={index}><dt>{itemMenu?.fields.find(field => field.name === name)?.label ?? name}</dt><dd>{value || '—'}</dd></div>)}</dl>}
            {current?.kind === 'wiki' && !trash && !dirty ? <WikiSections key={current.revision} projectId={projectId} document={current} onDirty={setSectionDirty}
              onSave={(saved) => { setCurrent(saved); setDraft(toDraft(saved)); updated(saved); links.refresh(); }} reload={() => void reload()} />
              : <DesignMarkdown body={parts.content} projectId={projectId} />}
          </> : <>
            {itemMenu && itemMenu.fields.length > 0 && <div className="entry-metadata">{itemMenu.fields.map((field) =>
              <PropertyInput key={field.name} field={field} disabled={pending} value={parts.properties.find(([name]) => name === field.name)?.[1] ?? ''}
                onChange={(value) => change({ body: setProperty(draft.body, field.name, value),
                  ...(field.name === titleBinding && (!draft.title || draft.title === parts.properties.find(([key]) => key === titleBinding)?.[1]) && { title: value }) })} />)}</div>}
            <div className={`editing-columns ${mode === 'split' ? 'split' : ''}`}>
              <textarea className="markdown-input" aria-label={t('body')} value={parts.content} placeholder={t('bodyPlaceholder')} disabled={pending} onChange={(event) => changeContent(event.target.value)} spellCheck={false} />
              {mode === 'split' && <DesignMarkdown body={parts.content} projectId={projectId} />}
            </div>
          </>}
          {current && !trash && !readOnly && <><Attachments key={id} projectId={projectId} ownerId={current.id} ownerKind="document" />
            <RecheckPanel projectId={projectId} document={current} /></>}
        </div>
      </div>
    </div>
    {details && !trash && !readOnly && <aside className="document-detail">
      <div className="detail-head"><h2>{t('detail')}</h2><button className="icon-button small" title={t('showDetails')} aria-label={t('showDetails')} onClick={toggleDetails}><ChevronDown size={15} /></button></div>
      <label className="field"><span>{t('kind')}</span><select value={draft.kind} disabled={pending || sectionDirty} onChange={(event) => { setTemplate(''); change({ kind: event.target.value }); }}>
        {[...new Set([...kinds, draft.kind])].map((kind) => <option value={kind} key={kind}>{known(kind)}</option>)}
      </select></label>
      <label className="field"><span>{t('status')}</span><select value={draft.status} disabled={pending || sectionDirty} onChange={(event) => change({ status: event.target.value })}>
        {[...new Set([...statuses, draft.status])].map((status) => <option value={status} key={status}>{known(status)}</option>)}
      </select></label>
      {draft.kind === 'decision' && <label className="field"><span>{text('Decision topic', '결정 주제')}</span>
        <input value={draft.topic} disabled={pending || sectionDirty} onChange={(event) => change({ topic: event.target.value })} />
      </label>}
      <label className="field"><span>{text('Author', '작성자')}</span><input value={draft.author} disabled={pending || sectionDirty} onChange={(event) => change({ author: event.target.value })} /></label>
      <label className="field"><span>{text('Area', '작업 영역')}</span><input value={draft.area} disabled={pending || sectionDirty} onChange={(event) => change({ area: event.target.value })} /></label>
      <label className="field"><span>{t('tags')}</span><input value={draft.tags} disabled={pending || sectionDirty} placeholder={t('tagsHint')} onChange={(event) => change({ tags: event.target.value })} /></label>
      {normalizeTags(draft.tags).length > 0 && <div className="chips">{normalizeTags(draft.tags).map((tag) => <span className="chip" key={tag}>{tag}</span>)}</div>}
      {current && <>
        <div className="detail-divider" />
        <div className="detail-head"><h2><Link2 size={15} />{t('related')}</h2></div>
        {links.error && <ErrorText error={links.error} onRetry={links.refresh} />}
        {links.loading && <Loading />}
        {links.value && <>
          <RelatedList heading={t('links')} rows={links.value.links} open={open} removable={links.value.explicit_link_ids} remove={(targetId) => void updateLink(targetId, true)} disabled={pending} />
          <RelatedList heading={t('backlinks')} rows={links.value.backlinks} open={open} disabled={pending} />
          {links.value.unresolved?.length > 0 && <div className="related-list"><h3>{t('unresolved')}</h3><ul>{links.value.unresolved.map((value) => <li key={value}>{value}</li>)}</ul></div>}
          {links.value.relations?.map((edge) => <div className="knowledge-file" key={`${edge.source_id}:${edge.target_id}`}>
            <small>{{ related: text('Related', '관련'), supersedes: text('Supersedes', '대체'), implements: text('Implements', '수행'), cites: text('Cites', '원본 자료') }[edge.relation]}</small>
            <button className="text-button" onClick={() => open(edge.source_id)}>{edge.source_title}</button>
            <span aria-hidden="true">↓</span><button className="text-button" onClick={() => open(edge.target_id)}>{edge.target_title}</button>
          </div>)}
          <div className="knowledge-panel">
            <label className="field"><span>{text('Relation type', '관계 유형')}</span><select value={relation} onChange={(event) => setRelation(event.target.value as Relation)}>
              {(['related', 'supersedes', 'implements', 'cites'] as const).map((item) => <option key={item} value={item}>{{
                related: text('Related', '관련'), supersedes: text('Supersedes', '대체'), implements: text('Implements', '수행'), cites: text('Cites', '원본 자료'),
              }[item]}</option>)}
            </select></label>
            <label className="field"><span>{text('Target document', '대상 문서')}</span>
              <input list={`targets-${titleId}`} value={linkTarget} onChange={(event) => setLinkTarget(event.target.value)} /></label>
            <datalist id={`targets-${titleId}`}>{documents.filter((item) => item.id !== id).map((item) =>
              <option value={item.id} key={item.id}>{item.title}</option>)}</datalist>
            <button className="icon-button accent-button small" title={t('addLink')} aria-label={t('addLink')} disabled={!linkTarget.trim() || pending} onClick={() => void updateLink(linkTarget.trim())}><Plus size={15} /></button>
          </div>
        </>}
      </>}
    </aside>}
    {history && current && <VersionHistory projectId={projectId} document={current} onClose={() => setHistory(false)} onRestore={(restored) => {
      setCurrent(restored);
      setDraft(toDraft(restored));
      setChanges(false);
      updated(restored);
      links.refresh();
      notice(t('restored'));
    }} dirty={dirty || sectionDirty} />}
  </div>;
}

function RelatedList({ heading, rows, open, remove, removable, disabled }: {
  heading: string; rows: KnowledgeDocument[]; open: (id: string) => void; remove?: (id: string) => void; removable?: string[]; disabled: boolean;
}) {
  const { t } = useLanguage();
  if (!rows?.length) return null;
  return <div className="related-list"><h3>{heading}</h3>{rows.map((row) => <div key={row.id} className="related-row">
    <button className="text-button" onClick={() => open(row.id)}>{row.title}</button>
    {remove && (!removable || removable.includes(row.id)) && <button className="icon-button small" disabled={disabled} title={t('removeLink')} aria-label={t('removeLink')} onClick={() => remove(row.id)}><Trash2 size={13} /></button>}
  </div>)}</div>;
}

function VersionHistory({ projectId, document, onClose, onRestore, dirty }: {
  projectId: string; document: KnowledgeDocument; onClose: () => void; onRestore: (document: KnowledgeDocument) => void; dirty: boolean;
}) {
  const { t, date } = useLanguage();
  const { confirm } = useActions();
  const [selected, setSelected] = useState<DocumentVersion>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const [compare, setCompare] = useState(false);
  const read = useCallback(() => dispatch('document_history', { project_id: projectId, id: document.id }), [document.id, projectId]);
  const history = useResource(read);
  const version = selected ?? history.value?.[0];
  const restore = async () => {
    if (!version || !await confirm({ title: t('revisionRestore'), description: dirty ? t('dirty') : undefined, action: t('restore') })) return;
    setPending(true);
    setError('');
    try {
      onRestore(await dispatch('restore_version', { project_id: projectId, id: document.id, revision: version.revision, expected_revision: document.revision }));
      onClose();
    } catch (reason) { setError(errorMessage(reason)); } finally { setPending(false); }
  };
  return <Modal title={t('revisionHistory')} onClose={onClose} className="wide-modal">
    {history.loading && <Loading />}
    <ErrorText error={history.error || error} onRetry={history.error ? history.refresh : undefined} />
    <div className="history-view">
      <div className="history-list">{[...(history.value ?? [])].sort((a, b) => b.revision - a.revision).map((item) =>
        <button className="record-row" aria-current={version?.revision === item.revision ? 'true' : undefined} key={item.revision} onClick={() => setSelected(item)}>
          <History size={16} /><span className="record-row-content"><strong>{t('revision')} {item.revision}</strong><small>{date(item.updated_at ?? item.created_at)}</small></span>
        </button>)}</div>
      {version && <div className="version-content">
        <div className="detail-head"><h3>{version.title}</h3><button className="text-button" aria-pressed={compare} onClick={() => setCompare(!compare)}>{t('revisionDiff')}</button></div>
        {version.action?.includes(': ') && <p>{version.action.split(': ').slice(1).join(': ')}</p>}
        {compare ? <pre className="diff-text">{diffLines(version.body ?? '', document.body ?? '').map((part, index) =>
          <span key={index} className={part.added ? 'diff-added' : part.removed ? 'diff-removed' : ''}>{part.value}</span>)}</pre>
          : <Markdown body={version.body ?? ''} />}
      </div>}
    </div>
    <div className="modal-actions"><button className="button secondary" onClick={onClose}>{t('close')}</button>
      <button className="button primary" disabled={!version || version.revision === document.revision || pending} onClick={() => void restore()}><Pencil size={15} />{t('restore')}</button>
    </div>
  </Modal>;
}
