import { useCallback, useContext, useDeferredValue, useEffect, useId, useRef, useState } from 'react';
import { ArchiveRestore, ChevronDown, FileText, History, Link2, ListFilter, PanelRight, Pencil, Plus, Star, Trash2 } from 'lucide-react';
import { diffLines } from 'diff';
import { dispatch, errorMessage, type DocumentVersion, type KnowledgeDocument } from '../api';
import { Empty, ErrorText, Filter, Loading, Markdown, Modal, useActions, useDirty, useExternalChanges, usePages, useResource, useWorkspaceKey } from '../components/ui';
import { useLanguage } from '../i18n';
import { MenusContext, menuBody, menuKind, setProperty, splitBody, type CustomMenu, type MenuField } from '../menus';

const kinds = ['note', 'overview', 'planning', 'architecture', 'specification', 'decision', 'history', 'troubleshooting', 'guide', 'wiki', 'glossary', 'artifact', 'issue', 'memory', 'api', 'database', 'meeting'];
const statuses = ['draft', 'active', 'deprecated', 'archived'];
type Folder = 'all' | 'favorites' | 'trash';
type EditorMode = 'edit' | 'preview' | 'split';
type Draft = Pick<KnowledgeDocument, 'title' | 'body' | 'kind' | 'status'> & { tags: string; favorite: boolean };

function newDraft(wiki: boolean, menu?: CustomMenu): Draft {
  if (menu) return { title: '', body: menuBody(menu), kind: menuKind(menu), status: 'active', tags: '', favorite: false };
  return { title: '', body: '', kind: wiki ? 'wiki' : 'note', status: 'draft', tags: '', favorite: false };
}

function toDraft(document: KnowledgeDocument): Draft {
  return { title: document.title, body: document.body ?? '', kind: document.kind, status: document.status ?? 'active', tags: (document.tags ?? []).join(', '), favorite: Boolean(document.favorite) };
}

function normalizeTags(value: string): string[] {
  return [...new Set(value.split(',').map((tag) => tag.trim()).filter(Boolean))];
}

export function Documents({ projectId, wiki = false, menu, openId }: { projectId: string; wiki?: boolean; menu?: CustomMenu; openId?: string }) {
  const { t, date, known } = useLanguage();
  const { confirm } = useActions();
  const menuFilter = menu && menuKind(menu);
  const [folder, setFolder] = useState<Folder>('all');
  const [filter, setFilter] = useState('');
  const query = useDeferredValue(filter.trim());
  const [tagFilter, setTagFilter] = useState('');
  const [skipId, setSkipId] = useState<string>();
  const [selection, setSelection] = useState<string | null>(openId ?? null);
  const [mobileEditor, setMobileEditor] = useState(Boolean(openId));
  const [details, setDetails] = useState(() => window.innerWidth > 1040 || (window.innerWidth > 750 && window.innerWidth <= 900));
  const [width, setWidth] = useState(280);
  const read = useCallback((offset: number, limit: number) => dispatch('list_documents', {
    project_id: projectId, trash: folder === 'trash', favorite: folder === 'favorites', query: query || undefined,
    literal: true, kind: menuFilter ?? (wiki ? 'wiki' : undefined), tag: tagFilter || undefined, offset, limit,
  }), [folder, menuFilter, projectId, query, tagFilter, wiki]);
  const documents = usePages(read);
  const readTags = useCallback(() => dispatch('list_tags', { project_id: projectId }), [projectId]);
  const loadedTags = useResource(readTags);
  useExternalChanges(() => { documents.refresh(); loadedTags.refresh(); });
  const shown = documents.value.filter((item) => item.id !== skipId);
  const tags = loadedTags.value?.map((item) => item.tag) ?? [];
  const editorId = selection ?? (!documents.loading ? shown[0]?.id : undefined);
  useEffect(() => { if (!selection && editorId) setSelection(editorId); }, [editorId, selection]);
  const [changes, setChanges] = useState(false);
  useDirty(changes);
  const choose = async (id: string | null) => {
    if (id === editorId) {
      setMobileEditor(true);
      return;
    }
    if (changes && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setSelection(id);
    setChanges(false);
    setMobileEditor(Boolean(id));
  };
  const browse = async (next: Folder) => {
    if (next === folder) return;
    if (changes && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setChanges(false);
    setSelection(null);
    setMobileEditor(false);
    setTagFilter('');
    setSkipId(undefined);
    setFolder(next);
  };
  const create = () => void choose('new');
  useWorkspaceKey('n', create, folder !== 'trash');
  const widthStyle = { '--list-width': `${width}px` } as React.CSSProperties;
  const resize = (value: number) => setWidth(Math.max(220, Math.min(400, value)));
  const endEditor = () => {
    setSkipId(editorId);
    setSelection(null);
    setMobileEditor(false);
    setChanges(false);
    documents.refresh();
    loadedTags.refresh();
  };
  return <section className={`records ${mobileEditor ? 'mobile-editor' : ''}`} style={widthStyle}>
    <div className="record-list">
      <div className="list-head">
        <div className="list-heading"><div><h1>{menu?.name ?? t(wiki ? 'wiki' : 'documents')}</h1><p>{shown.length.toLocaleString()} {t('matching')}</p></div>
          {folder !== 'trash' && <button className="icon-button accent-button" title={t('newDocument')} aria-label={t('newDocument')} onClick={create}><Plus size={19} /></button>}
        </div>
        <Filter value={filter} onChange={setFilter} label={t('filterDocuments')} icon={ListFilter} />
        <div className="list-tabs" role="group" aria-label={t('list')}>
          {(['all', 'favorites', 'trash'] as const).map((item) => <button key={item} aria-pressed={folder === item} onClick={() => void browse(item)}>{t(item)}</button>)}
        </div>
        {tags.length > 0 && folder !== 'trash' && <label className="list-select"><span>{t('tags')}</span>
          <select value={tagFilter} onChange={(event) => setTagFilter(event.target.value)} aria-label={t('tags')}>
            <option value="">{t('all')}</option>{tags.map((tag) => <option key={tag}>{tag}</option>)}
          </select></label>}
      </div>
      <div className="list-body">
        {documents.error && <ErrorText error={documents.error} onRetry={documents.refresh} />}
        {documents.loading && <Loading />}
        {!documents.loading && !documents.error && shown.length === 0 && <p className="list-empty">{t(folder === 'trash' ? 'trashEmpty' : filter || tagFilter ? 'noResults' : 'noDocuments')}</p>}
        {shown.map((document) => <button key={document.id} className="record-row" aria-current={editorId === document.id ? 'true' : undefined} onClick={() => void choose(document.id)}>
          <FileText size={17} className="record-icon" />
          <span className="record-row-content"><strong>{document.title}</strong><small>{(menu && splitBody(document.body ?? '').properties.map(([, value]) => value).filter(Boolean).slice(0, 2).join(' · ')) || known(document.kind)} · {date(document.updated_at)}</small></span>
          {document.favorite && <Star size={13} className="favorite-icon" fill="currentColor" />}
        </button>)}
        {documents.more && <button className="text-button load-more" disabled={documents.loading} onClick={() => void documents.loadMore()}>{t('loadMore')}</button>}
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
    {editorId ? <DocumentEditor key={`${folder}:${editorId}`} projectId={projectId} id={editorId} wiki={wiki} menu={menu} trash={folder === 'trash'}
      documents={shown} details={details} toggleDetails={() => setDetails(!details)} setChanges={setChanges}
      back={() => setMobileEditor(false)} open={(id) => void choose(id)}
      updated={(document) => {
        setSelection(document.id);
        documents.refresh();
        loadedTags.refresh();
      }}
      removed={endEditor} /> : <Empty icon={FileText} title={t('noSelection')} description={t('noSelectionHint')}
        action={folder !== 'trash' && <button className="button secondary" onClick={create}><Plus size={16} />{t('newDocument')}</button>} />}
    <span className="visually-hidden" role="status">{changes ? t('dirty') : ''}</span>
  </section>;
}

function DocumentEditor({ projectId, id, wiki, menu, trash, documents, details, toggleDetails, setChanges, back, open, updated, removed }: {
  projectId: string; id: string; wiki: boolean; menu?: CustomMenu; trash: boolean; documents: KnowledgeDocument[]; details: boolean;
  toggleDetails: () => void; setChanges: (value: boolean) => void; back: () => void; open: (id: string) => void;
  updated: (document: KnowledgeDocument) => void; removed: () => void;
}) {
  const { t, known, date } = useLanguage();
  const { notice, confirm } = useActions();
  const [current, setCurrent] = useState<KnowledgeDocument>();
  const [draft, setDraft] = useState(() => newDraft(wiki, menu));
  const menus = useContext(MenusContext);
  // 전체 문서 목록에서 연 메뉴 항목에도 같은 입력 필드를 보여준다.
  const itemMenu = menus.find((item) => menuKind(item) === draft.kind);
  const parts = itemMenu ? splitBody(draft.body) : { properties: [], content: draft.body };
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
  const dirty = JSON.stringify(draft) !== JSON.stringify(current ? toDraft(current) : newDraft(wiki, menu));
  useEffect(() => {
    if (document.value) {
      setCurrent(document.value);
      setDraft(toDraft(document.value));
    }
  }, [document.value]);
  useEffect(() => { setChanges(dirty); }, [dirty, setChanges]);
  useEffect(() => { if (id === 'new') title.current?.focus(); }, [id]);

  const save = async () => {
    if (pending || trash || !draft.title.trim() || (!dirty && current)) return;
    setPending(true);
    setError('');
    try {
      const saved = await dispatch('save_document', {
        project_id: projectId, id: current?.id, revision: current?.revision, ...draft,
        title: draft.title.trim(), tags: normalizeTags(draft.tags),
      });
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
  useExternalChanges(() => { if (id !== 'new' && !dirty) { document.refresh(); if (!trash) links.refresh(); } });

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
    if (dirty && !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    setError('');
    document.refresh();
  };
  const updateLink = async (targetId: string, remove = false) => {
    if (!targetId || pending) return;
    setPending(true);
    setError('');
    try {
      await dispatch(remove ? 'unlink_documents' : 'link_documents', { project_id: projectId, id, target_id: targetId });
      setLinkTarget('');
      links.refresh();
    } catch (reason) { setError(errorMessage(reason)); } finally { setPending(false); }
  };

  if (id !== 'new' && !current) return <div className="record-loading">
    <button className="text-button mobile-back" onClick={back}>‹ {t('back')}</button>
    {document.error ? <ErrorText error={document.error} onRetry={document.refresh} /> : <Loading />}
  </div>;
  return <div className={`document-workspace ${details ? 'with-details' : ''}`}>
    <div className="document-editor">
      <header className="editor-toolbar">
        <button className="text-button mobile-back" onClick={back}>‹ {t('back')}</button>
        {trash ? <span className="chip neutral">{t('trash')}</span> : <div className="segmented" role="group" aria-label={t('body')}>
          {(['edit', 'preview', 'split'] as const).map((view) => <button aria-pressed={mode === view} key={view} onClick={() => setMode(view)}>{t(view)}</button>)}
        </div>}
        <div className="toolbar-actions">
          {current && !trash && <>
            <button className={`icon-button ${draft.favorite ? 'is-favorite' : ''}`} disabled={pending} title={t('favorites')} aria-label={t('favorites')} aria-pressed={draft.favorite} onClick={setFavorite}><Star size={17} fill={draft.favorite ? 'currentColor' : 'none'} /></button>
            <button className="icon-button" title={t('revisionHistory')} aria-label={t('revisionHistory')} onClick={() => setHistory(true)}><History size={17} /></button>
            <button className="icon-button" disabled={pending} title={t('delete')} aria-label={t('delete')} onClick={() => void remove()}><Trash2 size={17} /></button>
          </>}
          {!trash && <button className="icon-button detail-toggle" aria-label={t('showDetails')} aria-pressed={details} title={t('showDetails')} onClick={toggleDetails}><PanelRight size={17} /></button>}
          {trash ? <><button className="button danger compact" disabled={pending} onClick={() => void purge()}><Trash2 size={15} />{t('purge')}</button>
            <button className="button primary compact" disabled={pending} onClick={() => void restore()}><ArchiveRestore size={16} />{t('restore')}</button></>
            : <button className="button primary compact" disabled={pending || !draft.title.trim() || (!dirty && Boolean(current))} onClick={() => void save()}>{pending ? t('saving') : t('save')}</button>}
        </div>
      </header>
      <div className="editor-scroll">
        <div className="document-sheet">
          {error && <ErrorText error={error} />}
          {error === t('revisionConflict') && <button className="text-button" onClick={() => void reload()}>{t('reload')}</button>}
          {document.error && current && <ErrorText error={document.error} onRetry={document.refresh} />}
          <div className="document-kicker"><FileText size={15} />{known(draft.kind)}{current && <span className="muted">v{current.revision}</span>}</div>
          {mode === 'preview' || trash ? <h1 className="document-title">{draft.title || t('untitled')}</h1>
            : <><label className="visually-hidden" htmlFor={titleId}>{t('title')}</label><input className="document-title title-input" id={titleId}
              ref={title} value={draft.title} placeholder={t('untitled')} onChange={(event) => change({ title: event.target.value })} disabled={pending} /></>}
          {current && <p className="document-date">{t('updated')} {date(current.updated_at)}{dirty && <span className="dirty-dot" title={t('dirty')} />}</p>}
          {trash || mode === 'preview' ? <>
            {parts.properties.length > 0 && <dl className="properties">{parts.properties.map(([name, value], index) =>
              <div key={index}><dt>{name}</dt><dd>{value || '—'}</dd></div>)}</dl>}
            <Markdown body={parts.content} />
          </> : <>
            {itemMenu && itemMenu.fields.length > 0 && <div className="entry-metadata">{itemMenu.fields.map((field) =>
              <PropertyInput key={field.name} field={field} disabled={pending} value={parts.properties.find(([name]) => name === field.name)?.[1] ?? ''}
                onChange={(value) => change({ body: setProperty(draft.body, field.name, value) })} />)}</div>}
            <div className={`editing-columns ${mode === 'split' ? 'split' : ''}`}>
              <textarea className="markdown-input" aria-label={t('body')} value={parts.content} placeholder={t('bodyPlaceholder')} disabled={pending} onChange={(event) => changeContent(event.target.value)} spellCheck={false} />
              {mode === 'split' && <Markdown body={parts.content} />}
            </div>
          </>}
        </div>
      </div>
    </div>
    {details && !trash && <aside className="document-detail">
      <div className="detail-head"><h2>{t('detail')}</h2><button className="icon-button small" title={t('showDetails')} aria-label={t('showDetails')} onClick={toggleDetails}><ChevronDown size={15} /></button></div>
      <label className="field"><span>{t('kind')}</span><select value={draft.kind} disabled={pending} onChange={(event) => change({ kind: event.target.value })}>
        {[...new Set([...kinds, draft.kind])].map((kind) => <option value={kind} key={kind}>{known(kind)}</option>)}
      </select></label>
      <label className="field"><span>{t('status')}</span><select value={draft.status} disabled={pending} onChange={(event) => change({ status: event.target.value })}>
        {[...new Set([...statuses, draft.status])].map((status) => <option value={status} key={status}>{known(status)}</option>)}
      </select></label>
      <label className="field"><span>{t('tags')}</span><input value={draft.tags} disabled={pending} placeholder={t('tagsHint')} onChange={(event) => change({ tags: event.target.value })} /></label>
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
          {documents.some((item) => item.id !== id && !links.value?.links.some((link) => link.id === item.id)) && <div className="link-actions">
            <select value={linkTarget} aria-label={t('addLink')} onChange={(event) => setLinkTarget(event.target.value)}>
              <option value="">{t('addLink')}</option>
              {documents.filter((item) => item.id !== id && !links.value?.links.some((link) => link.id === item.id)).map((item) => <option value={item.id} key={item.id}>{item.title}</option>)}
            </select><button className="icon-button accent-button small" title={t('addLink')} aria-label={t('addLink')} disabled={!linkTarget || pending} onClick={() => void updateLink(linkTarget)}><Plus size={15} /></button>
          </div>}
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
    }} dirty={dirty} />}
  </div>;
}

function PropertyInput({ field, value, disabled, onChange }: {
  field: MenuField; value: string; disabled: boolean; onChange: (value: string) => void;
}) {
  if (field.type === 'checkbox') return <label className="field check-field"><input type="checkbox" checked={value === 'true'} disabled={disabled} onChange={(event) => onChange(String(event.target.checked))} /><span>{field.name}</span></label>;
  return <label className="field"><span>{field.name}</span>
    {field.type === 'select' ? <select value={value} disabled={disabled} onChange={(event) => onChange(event.target.value)}>
      {[...new Set(['', ...(field.options ?? []), value])].map((option) => <option value={option} key={option}>{option || '—'}</option>)}
    </select> : <input type={field.type} value={value} disabled={disabled} onChange={(event) => onChange(event.target.value)} />}
  </label>;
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
