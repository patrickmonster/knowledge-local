import { useCallback, useEffect, useRef, useState } from 'react';
import { Code2, FileText, Search as SearchIcon, ThumbsDown, ThumbsUp, Waypoints } from 'lucide-react';
import { dispatch, errorMessage, type SearchMode, type SearchResult } from '../api';
import { Empty, ErrorText, Loading, Markdown, SearchForm, useActions, useResource } from '../components/ui';
import { SourcePreview } from './SourcePreview';
import { useLanguage } from '../i18n';

const modes = ['keyword', 'semantic', 'hybrid', 'graph'] as const;

function Highlight({ value, query }: { value: string; query: string }) {
  const index = query ? value.toLocaleLowerCase().indexOf(query.toLocaleLowerCase()) : -1;
  if (index < 0) return value;
  return <>{value.slice(0, index)}<mark>{value.slice(index, index + query.length)}</mark>{value.slice(index + query.length)}</>;
}

export function Search({ projectId, focusKey, openDocument, openGraph, openSettings }: {
  projectId: string; focusKey: number; openDocument: (id: string) => void; openGraph: (id?: string) => void; openSettings: () => void;
}) {
  const { t } = useLanguage();
  const [input, setInput] = useState('');
  const [query, setQuery] = useState('');
  const [mode, setMode] = useState<SearchMode>('keyword');
  const [selection, setSelection] = useState('');
  const [mobileDetail, setMobileDetail] = useState(false);
  const search = useCallback(() => dispatch('search', { project_id: projectId, query, mode }), [projectId, query, mode]);
  const results = useResource(search, Boolean(query));
  const readEmbedding = useCallback(() => dispatch('get_embedding_status', {}), []);
  const embedding = useResource(readEmbedding);
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => { inputRef.current?.focus(); }, [focusKey]);
  const rows = results.value ?? [];
  const searchId = rows.find((row) => row.search_id)?.search_id;
  const current = rows.find((row) => row.id === selection) ?? rows[0];
  const missingModel = embedding.value?.ready === false && mode === 'semantic';

  const begin = () => {
    if (!input.trim()) return;
    setSelection('');
    setMobileDetail(false);
    results.setValue(undefined);
    if (query === input.trim()) results.refresh();
    else setQuery(input.trim());
  };
  const changeMode = (next: SearchMode) => {
    if (mode === next) return;
    setSelection('');
    setMobileDetail(false);
    results.setValue(undefined);
    setMode(next);
  };
  return <div className="search-page">
    <header className="page-heading"><h1>{t('search')}</h1></header>
    <div className="search-controls">
      <SearchForm value={input} onChange={setInput} onSubmit={begin} label={t('searchInput')} button={t('runSearch')} inputRef={inputRef} icon={SearchIcon} />
      <div className="segmented search-modes" role="group" aria-label={t('search')}>
        {modes.map((item) => <button aria-pressed={mode === item} key={item} onClick={() => changeMode(item)}>{t(item)}</button>)}
      </div>
      {missingModel && <p className="search-notice">{t('modelNeeded')} <button className="text-button" onClick={openSettings}>{t('settings')}</button></p>}
    </div>
    {!query ? <Empty icon={SearchIcon} title={t('searchPrompt')} description={t('searchHint')} />
      : <section className={`search-result-grid ${mobileDetail ? 'mobile-result' : ''}`}>
        <div className="search-results">
          <div className="list-heading"><h2>{t('result')}</h2>{!results.loading && <span className="chip neutral">{rows.length}</span>}</div>
          {results.loading && <Loading />}
          <ErrorText error={results.error} onRetry={results.refresh} />
          {!results.loading && !results.error && !rows.length && <p className="list-empty">{t('noResults')}</p>}
          {searchId && <SearchFeedback key={searchId} projectId={projectId} searchId={searchId} />}
          {rows.map((row) => <button key={row.id} className="record-row search-row" aria-current={row.id === current?.id ? 'true' : undefined}
            onClick={() => { setSelection(row.id); setMobileDetail(true); }}>
            {row.path ? <Code2 size={18} className="record-icon" /> : <FileText size={18} className="record-icon" />}
            <span className="record-row-content"><strong><Highlight value={row.title} query={query} /></strong>
              <small><Highlight value={(row.path ? `${row.path}${row.line ? `:${row.line}` : ''}` : row.body ?? '').replace(/\s+/g, ' ')} query={query} /></small>
            </span>
          </button>)}
        </div>
        {current ? <ResultDetail key={current.id} projectId={projectId} row={current} query={query} openDocument={openDocument} openGraph={openGraph} back={() => setMobileDetail(false)} />
          : <Empty icon={FileText} title={t('searchDetail')} />}
      </section>}
  </div>;
}

function ResultDetail({ projectId, row, query, openDocument, openGraph, back }: {
  projectId: string; row: SearchResult; query: string; openDocument: (id: string) => void; openGraph: (id?: string) => void; back: () => void;
}) {
  const { t, known } = useLanguage();
  const [source, setSource] = useState(false);
  const path = row.path ?? row.source?.path;
  const sourceKind = row.source_type ?? row.kind;
  const documentId = row.document_id ?? row.source?.document_id ?? (!row.path && !row.node_id && sourceKind === 'document' ? row.id : undefined);
  return <article className="result-detail">
    <button className="text-button mobile-back" onClick={back}>‹ {t('back')}</button>
    <div className="document-kicker">{row.path ? <Code2 size={16} /> : <FileText size={16} />}{sourceKind && known(sourceKind)}</div>
    <h2><Highlight value={row.title} query={query} /></h2>
    {row.path && <p className="code-path">{row.path}{row.line ? `:${row.line}` : ''}</p>}
    <div className="button-row">
      {documentId && <button className="button secondary" onClick={() => openDocument(documentId)}>{t('openDocument')}</button>}
      {path && <button className="button secondary" onClick={() => setSource(true)}><Code2 size={16} />{t('sourceView')}</button>}
      {row.node_id && <button className="button secondary" onClick={() => openGraph(row.node_id)}><Waypoints size={16} />{t('openGraph')}</button>}
    </div>
    {source && path && <SourcePreview projectId={projectId} path={path} line={row.line ?? row.source?.line} close={() => setSource(false)} />}
    {row.path ? <pre className="source-snippet"><Highlight value={row.body ?? ''} query={query} /></pre> : <Markdown body={row.body ?? ''} />}
  </article>;
}

function SearchFeedback({ projectId, searchId }: { projectId: string; searchId: string }) {
  const { t } = useLanguage();
  const { notice } = useActions();
  const [choice, setChoice] = useState<boolean>();
  const [pending, setPending] = useState(false);
  const vote = async (helpful: boolean) => {
    setPending(true);
    try {
      await dispatch('submit_feedback', { project_id: projectId, search_id: searchId, helpful });
      setChoice(helpful);
    } catch (reason) { notice(errorMessage(reason), true); } finally { setPending(false); }
  };
  return <div className="search-vote">
    <button className="icon-button small" aria-label={t('resultHelpful')} title={t('resultHelpful')} aria-pressed={choice === true} disabled={pending} onClick={() => void vote(true)}><ThumbsUp size={14} /></button>
    <button className="icon-button small" aria-label={t('resultUnhelpful')} title={t('resultUnhelpful')} aria-pressed={choice === false} disabled={pending} onClick={() => void vote(false)}><ThumbsDown size={14} /></button>
  </div>;
}
