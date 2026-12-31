import { useCallback, useEffect, useRef, useState } from 'react';
import { MessagesSquare, Code2, FileText, Search as SearchIcon, ThumbsDown, ThumbsUp, Waypoints } from 'lucide-react';
import { dispatch, errorMessage, type ChatHit, type SearchMode } from '../api';
import { Empty, ErrorText, Loading, Markdown, SearchForm, useActions, usePages, useResource } from '../components/ui';
import { providers } from './AiConnections';
import { SourcePreview } from './SourcePreview';
import { useLanguage } from '../i18n';
import { useRetrievalLanguage, type Diagnostics, type RelatedGraph, type RetrievalHit } from './retrievalApi';
import { RetrievalSettings } from './RetrievalSettings';
import './retrieval.css';

const modes = ['keyword', 'semantic', 'hybrid', 'graph'] as const;

function Highlight({ value, query }: { value: string; query: string }) {
  const index = query ? value.toLocaleLowerCase().indexOf(query.toLocaleLowerCase()) : -1;
  if (index < 0) return value;
  return <>{value.slice(0, index)}<mark>{value.slice(index, index + query.length)}</mark>{value.slice(index + query.length)}</>;
}

export function Search({ projectId, focusKey, openChat, openDocument, openGraph, openSettings }: {
  projectId: string; focusKey: number; openChat: (hit: ChatHit) => void; openDocument: (id: string) => void; openGraph: (id?: string) => void; openSettings: () => void;
}) {
  const { t } = useLanguage();
  const l = useRetrievalLanguage();
  const [selectedProjects, setSelectedProjects] = useState<string[]>(projectId ? [projectId] : []);
  const [chatsOnly, setChatsOnly] = useState(!projectId);
  const [includeGeneral, setIncludeGeneral] = useState(true);
  const [exact, setExact] = useState(false);
  const [regex, setRegex] = useState(false);
  const [matchCase, setMatchCase] = useState(false);
  const [context, setContext] = useState(2);
  const [synonyms, setSynonyms] = useState(true);
  const [graph, setGraph] = useState(false);
  const [minScore, setMinScore] = useState('');
  const [qualityProject, setQualityProject] = useState(projectId);
  const listProjects = useCallback(() => dispatch('list_projects', {}), []);
  const projects = useResource(listProjects);
  const multiProject = selectedProjects.length !== 1 || selectedProjects[0] !== projectId;
  const [input, setInput] = useState('');
  const [query, setQuery] = useState('');
  const [mode, setMode] = useState<SearchMode>('keyword');
  const [selection, setSelection] = useState('');
  const [mobileDetail, setMobileDetail] = useState(false);
  const search = useCallback(async () => {
    if (exact) {
      const hits = (await Promise.all(selectedProjects.map((id) => dispatch('grep_documents', {
        project_id: id, query, regex, case_sensitive: matchCase, context,
      })))).flat();
      return { hits, requested_mode: 'grep', actual_mode: 'grep' };
    }
    const options = { query, mode, graph, no_synonyms: !synonyms, min_score: minScore === '' ? undefined : Number(minScore) };
    return multiProject
      ? dispatch('search_across_projects', { ...options, project_ids: selectedProjects })
      : dispatch('search_report', { ...options, project_id: projectId });
  }, [context, exact, graph, matchCase, minScore, mode, multiProject, projectId, query, regex, selectedProjects, synonyms]);
  const results = useResource(search, Boolean(query) && !chatsOnly);
  const searchChats = useCallback(async (offset: number, limit: number) => {
    if (!query) return [];
    const hits = await dispatch('search_ai_chats', {
      query, project_ids: selectedProjects, include_general: includeGeneral, offset, limit,
      regex: exact && regex, case_sensitive: exact && matchCase,
    });
    return hits.map(hit => ({ id: `chat:${hit.id}:${hit.turn}`, hit }));
  }, [query, selectedProjects, includeGeneral, exact, regex, matchCase]);
  const chatResults = usePages(searchChats);
  const matches = chatResults.value;
  const readEmbedding = useCallback(() => dispatch('get_embedding_status', {}), []);
  const embedding = useResource(readEmbedding, Boolean(projectId));
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => { inputRef.current?.focus(); }, [focusKey]);
  const rows = chatsOnly ? [] : results.value?.hits ?? [];
  const previewChats = !chatsOnly && rows.length > 0 && !exact;
  const visibleChats = previewChats ? matches.slice(0, 3) : matches;
  const selectedChat = visibleChats.find(({ id }) => id === selection)?.hit;
  const searchId = rows.find((row) => row.search_id)?.search_id;
  const current = selectedChat ? undefined : rows.find((row) => keyFor(row) === selection) ?? rows[0];
  const missingModel = !chatsOnly && !exact && embedding.value?.ready === false && mode === 'semantic';

  const begin = () => {
    if (!input.trim()) return;
    setSelection('');
    setMobileDetail(false);
    results.setValue(undefined);
    if (query === input.trim()) { results.refresh(); chatResults.refresh(); }
    else setQuery(input.trim());
  };
  const showChats = () => {
    setChatsOnly(true);
    setMobileDetail(false);
  };
  const changeMode = (next: SearchMode) => {
    setChatsOnly(false);
    if (!chatsOnly && mode === next) return;
    setSelection('');
    setMobileDetail(false);
    if (mode === next) return;
    results.setValue(undefined);
    setMode(next);
  };
  return <div className="search-page">
    <header className="page-heading"><h1>{t('search')}</h1></header>
    <div className="search-controls">
      {projectId && <details className="retrieval-options">
        <summary>{l('검색 범위 및 옵션', 'Search scope and options')}</summary>
        <fieldset><legend>{l('프로젝트', 'Projects')}</legend>
          {(projects.value ?? [{ id: projectId, name: l('현재 프로젝트', 'Current project') }]).map((project) =>
            <label key={project.id}><input type="checkbox" checked={selectedProjects.includes(project.id)}
              disabled={selectedProjects.length === 1 && selectedProjects.includes(project.id)}
              onChange={(event) => { setSelection(''); setSelectedProjects((ids) => event.target.checked ? [...ids, project.id] : ids.filter((id) => id !== project.id)); }} /> {project.name}</label>)}
          <label><input type="checkbox" checked={includeGeneral} onChange={event => setIncludeGeneral(event.target.checked)} />
            {l('일반 대화 포함', 'Include chats without a project')}</label>
        </fieldset>
        <label><input type="checkbox" checked={exact} onChange={(event) => { setSelection(''); setExact(event.target.checked); setChatsOnly(false); }} /> {l('줄 단위 검색', 'Line search')}</label>
        {exact ? <>
          <label><input type="checkbox" checked={regex} onChange={(event) => setRegex(event.target.checked)} /> {l('정규식', 'Regular expression')}</label>
          <label><input type="checkbox" checked={matchCase} onChange={(event) => setMatchCase(event.target.checked)} /> {l('대소문자 구분', 'Match case')}</label>
          <label>{l('앞뒤 문맥', 'Context lines')} <input type="number" min={0} max={10} value={context} onChange={(event) => setContext(Math.max(0, Math.min(10, Number(event.target.value))))} /></label>
        </> : <>
          <label><input type="checkbox" checked={synonyms} onChange={(event) => setSynonyms(event.target.checked)} /> {l('용어집 동의어', 'Glossary synonyms')}</label>
          <label>{l('이번 검색의 점수 하한', 'Minimum score for this search')} <input type="number" min={0} max={2} step="any" value={minScore}
            onChange={(event) => { if (event.target.validity.valid) setMinScore(event.target.value); }} /></label>
          <label><input type="checkbox" checked={graph} onChange={(event) => setGraph(event.target.checked)} /> {l('관계와 개념으로 확장', 'Expand through links and concepts')}</label>
        </>}
      </details>}
      <SearchForm value={input} onChange={setInput} onSubmit={begin} label={chatsOnly ? l('대화 기록에서 검색…', 'Search chat history…') : l('문서, 코드, 대화 기록에서 검색…', 'Search documents, code and chats…')} button={t('runSearch')} inputRef={inputRef} icon={SearchIcon} />
      {projectId && !exact && <div className="segmented search-modes" role="group" aria-label={t('search')}>
        {modes.map((item) => <button aria-pressed={!chatsOnly && mode === item} key={item} onClick={() => changeMode(item)}>{t(item)}</button>)}
        <button aria-pressed={chatsOnly} onClick={showChats}>{t('aiHistory')}</button>
      </div>}
      {missingModel && <p className="search-notice">{t('modelNeeded')} <button className="text-button" onClick={openSettings}>{t('settings')}</button></p>}
    </div>
    {!chatsOnly && results.value && !results.loading && !exact && <div className="retrieval-diagnostics" aria-live="polite">
      {results.value.actual_mode && <DiagnosticsRow report={results.value} />}
      {results.value.projects?.map((report) => <DiagnosticsRow key={report.project_id}
        name={projects.value?.find((project) => project.id === report.project_id)?.name}
        report={{ ...report, requested_mode: results.value!.requested_mode }} />)}
    </div>}
    {!query ? <Empty icon={SearchIcon} title={t('searchPrompt')} description={chatsOnly ? l('저장된 질문과 답변을 검색하세요.', 'Search saved questions and answers.') : t('searchHint')} />
      : <section className={`search-result-grid ${chatsOnly && !matches.length ? 'chats-only' : ''} ${mobileDetail && (selectedChat || current) ? 'mobile-result' : ''}`}>
        <div className="search-results">
          {chatResults.loading && !matches.length && <Loading />}
          <ErrorText error={chatResults.error} onRetry={chatResults.refresh} />
          {matches.length > 0 && <div className="chat-results">
            <div className="list-heading"><h2>{t('aiHistory')}</h2>
              {!previewChats ? <span className="chip neutral">{matches.length}{chatResults.more && '+'}</span>
                : <button className="text-button" onClick={showChats}>{l('대화만 보기', 'Chats only')} ({matches.length}{chatResults.more && '+'})</button>}
            </div>
            {visibleChats.map(({ id, hit }) =>
              <button key={id} className="record-row search-row" aria-current={selection === id ? 'true' : undefined}
                onClick={() => { setSelection(id); setMobileDetail(true); }}>
                <MessagesSquare size={18} className="record-icon" />
                <span className="record-row-content">
                  <strong><Highlight value={hit.title} query={query} /></strong>
                  <small>{hit.project_id ? projects.value?.find(p => p.id === hit.project_id)?.name : t('aiGeneral')} · {providers[hit.provider]} · {hit.field === 'answer' ? l('답변', 'Answer') : hit.field === 'title' ? l('제목', 'Title') : l('질문', 'Question')}</small>
                  <small><Highlight value={hit.snippet} query={query} /></small>
                </span>
              </button>)}
            {!previewChats && chatResults.more && <button className="text-button" disabled={chatResults.loading}
              onClick={() => void chatResults.loadMore()}>{t('loadMore')}</button>}
          </div>}
          {!chatResults.loading && !chatResults.error && !matches.length && (chatsOnly || (!results.loading && !results.error && !rows.length)) && <p className="list-empty">{t('noResults')}</p>}
          {!chatsOnly && (rows.length > 0 || !matches.length || results.error || results.loading) && <>
            <div className="list-heading"><h2>{t('result')}</h2>{!results.loading && <span className="chip neutral">{rows.length}</span>}</div>
            {results.loading && <Loading />}
            <ErrorText error={results.error} onRetry={results.refresh} />
            {searchId && <SearchFeedback key={searchId} projectId={projectId} searchId={searchId} current={current} />}
            {rows.map((row) => <button key={keyFor(row)} className="record-row search-row" aria-current={current && keyFor(row) === keyFor(current) ? 'true' : undefined}
              onClick={() => { setSelection(keyFor(row)); setMobileDetail(true); }}>
              {row.path ? <Code2 size={18} className="record-icon" /> : <FileText size={18} className="record-icon" />}
              <span className="record-row-content"><strong><Highlight value={row.title} query={query} /></strong>
                <small>{(row.project_name || (multiProject && projects.value?.find((p) => p.id === row.project_id)?.name)) && <>{row.project_name ?? projects.value?.find((p) => p.id === row.project_id)?.name} · </>}<Highlight value={(row.path ? `${row.path}${row.line ? `:${row.line}` : ''}` : row.body ?? '').replace(/\s+/g, ' ')} query={query} /></small>
              </span>
            </button>)}
          </>}
        </div>
        {selectedChat ? <ChatResultDetail key={selectedChat.id} hit={selectedChat} query={query} openChat={openChat} back={() => setMobileDetail(false)} />
          : current ? <ResultDetail key={keyFor(current)} projectId={current.project_id} activeProject={projectId} row={current} query={query} openDocument={openDocument} openGraph={openGraph} back={() => setMobileDetail(false)} />
          : (!chatsOnly || matches.length > 0) && <Empty icon={matches.length ? MessagesSquare : FileText} title={t('searchDetail')} />}
      </section>}
    {!chatsOnly && !exact && !results.loading && !!results.value?.graph?.related.length && <RelatedDocuments graph={results.value.graph}
      projectId={projectId} activeProject={projectId} hits={rows} openDocument={openDocument} />}
    {!chatsOnly && !exact && !results.loading && results.value?.projects?.map((report) => !!report.graph?.related.length &&
      <RelatedDocuments key={report.project_id} graph={report.graph} projectId={report.project_id} name={report.project_name}
        activeProject={projectId} hits={rows} openDocument={openDocument} />)}
    {!chatsOnly && (projects.value?.length ?? 0) > 1 && <label className="retrieval-options">
      {l('검색 품질을 설정할 프로젝트', 'Project for retrieval settings')}
      <select value={qualityProject} onChange={(event) => setQualityProject(event.target.value)}>
        {projects.value?.map((project) => <option key={project.id} value={project.id}>{project.name}</option>)}
      </select>
    </label>}
    {projectId && !chatsOnly && <RetrievalSettings key={qualityProject} projectId={qualityProject} onEmbeddingChange={() => {
      embedding.refresh();
      results.refresh();
    }} />}
  </div>;
}

const keyFor = (hit: RetrievalHit) => `${hit.project_id}:${hit.id}:${hit.field ? hit.line : ''}`;

function RelatedDocuments({ graph, projectId, activeProject, name, hits, openDocument }: {
  graph: RelatedGraph; projectId: string; activeProject: string; name?: string;
  hits: RetrievalHit[]; openDocument: (id: string) => void;
}) {
  const l = useRetrievalLanguage();
  const [preview, setPreview] = useState('');
  const read = useCallback(() => dispatch('inspect_retrieval_document', { project_id: projectId, id: preview }), [preview, projectId]);
  const document = useResource(read, !!preview);
  const open = (id: string) => {
    if (projectId === activeProject) openDocument(id);
    else setPreview(id);
  };
  return <section className="retrieval-section">
    <h2>{l('그래프로 이어진 문서', 'Related documents')}{name && <> · {name}</>}</h2>
    {graph.related.map((doc) => <article key={doc.id}>
      <button className="text-button" onClick={() => open(doc.id)}>{doc.title}</button>
      <ul>{doc.via.map((path, index) => <li key={index}>
        {path.kind === 'concept'
          ? <>{path.name}{path.evidence && <> · {path.evidence}</>}{path.stale && <> · {l('이전 버전의 근거', 'Stale evidence')}</>}</>
          : <>{path.relation} · {path.direction === 'outgoing' ? '→' : '←'}</>}
        {path.document_id && <> · <button className="text-button" onClick={() => open(path.document_id!)}>
          {hits.find((hit) => hit.project_id === projectId && hit.document_id === path.document_id)?.title ?? path.document_id}
        </button></>}
      </li>)}</ul>
    </article>)}
    {preview && <article>
      <button className="text-button" onClick={() => setPreview('')}>{l('문서 미리보기 닫기', 'Close document preview')}</button>
      {document.loading && <Loading />}
      <ErrorText error={document.error} onRetry={document.refresh} />
      {document.value?.id === preview && <><h3>{document.value.title}</h3><Markdown body={document.value.body} /></>}
    </article>}
  </section>;
}

function DiagnosticsRow({ report, name }: { report: { requested_mode: string; actual_mode?: string; diagnostics?: Diagnostics; expanded_terms?: string[] }; name?: string }) {
  const l = useRetrievalLanguage();
  const { known } = useLanguage();
  const mode = report.actual_mode === 'keyword_fallback' ? l('키워드 대체', 'Keyword fallback') : known(report.actual_mode ?? '');
  const fallback = report.diagnostics?.fallback;
  return <p>{name && <strong>{name} · </strong>}{l('요청', 'Requested')} {known(report.requested_mode)} · {l('실행', 'Used')} {mode}
    {fallback && <> · {fallback === 'no_vectors' ? l('색인된 벡터 없음', 'No indexed vectors') : fallback === 'model_unavailable' ? l('모델 사용 불가', 'Model unavailable') : l('임베딩 오류', 'Embedding failed')}</>}
    {report.diagnostics && <> · {report.diagnostics.elapsed_ms.toFixed(1)} ms</>}
    {report.diagnostics?.scanned_chunks != null && <> · {report.diagnostics.scanned_chunks} {l('청크 비교', 'chunks compared')}</>}
    {report.diagnostics?.unindexed_chunks != null && <> · {report.diagnostics.unindexed_chunks}/{report.diagnostics.total_chunks} {l('미색인 청크 (벡터 비교 제외)', 'unindexed chunks (excluded from vector comparison)')}</>}
    {(report.diagnostics?.score_excluded ?? 0) > 0 && <> · {report.diagnostics?.score_excluded} {l('점수 하한 미달로 제외', 'excluded below minimum score')} ({report.diagnostics?.min_score})</>}
    {report.diagnostics?.code_index_error && <> · {l('코드 색인 검색 오류', 'Code index search failed')}</>}
    {report.diagnostics?.vector_review && <> · {l('벡터 검색 기준 도달', 'Vector review threshold reached')}</>}
    {!!report.expanded_terms?.length && <> · {l('확장', 'Expanded')} {report.expanded_terms.join(', ')}</>}</p>;
}

function ChatResultDetail({ hit, query, openChat, back }: {
  hit: ChatHit; query: string; openChat: (hit: ChatHit) => void; back: () => void;
}) {
  const { t } = useLanguage();
  const l = useRetrievalLanguage();
  const { id, project_id, provider } = hit;
  const read = useCallback(() => dispatch('get_ai_chat', { id, project_id, provider }), [id, project_id, provider]);
  const chat = useResource(read);
  const turn = chat.value?.[hit.turn];
  return <article key={hit.turn} className="result-detail">
    <button className="text-button mobile-back" onClick={back}>‹ {t('back')}</button>
    <header className="list-heading">
      <div className="document-kicker"><MessagesSquare size={16} />{t('aiHistory')}</div>
      <button className="button secondary compact" onClick={() => openChat(hit)}>{l('상세', 'Details')}</button>
    </header>
    <h2><Highlight value={hit.title} query={query} /></h2>
    {chat.loading && <Loading />}
    <ErrorText error={chat.error} onRetry={chat.refresh} />
    {chat.value && !turn && <p className="muted">{l('해당 문답을 찾을 수 없습니다.', 'This exchange could not be found.')}</p>}
    {turn && <>
      <div className="ai-question"><p><Highlight value={turn.question} query={query} /></p></div>
      <strong className="ai-byline">{providers[provider]}</strong>
      <Markdown body={turn.answer} />
      {turn.interruption && <p className="config-hint">{t(turn.interruption === 'timeout' ? 'aiPartialTimeout' : 'aiPartialError')}</p>}
    </>}
  </article>;
}

function ResultDetail({ projectId, activeProject, row, query, openDocument, openGraph, back }: {
  projectId: string; activeProject: string; row: RetrievalHit; query: string; openDocument: (id: string) => void; openGraph: (id?: string) => void; back: () => void;
}) {
  const { t, known } = useLanguage();
  const l = useRetrievalLanguage();
  const [source, setSource] = useState(false);
  const [fullDocument, setFullDocument] = useState(false);
  const path = row.path ?? row.source?.path;
  const sourceKind = row.source_type ?? row.kind;
  const documentId = row.document_id ?? row.source?.document_id ?? (!row.path && !row.node_id && sourceKind === 'document' ? row.id : undefined);
  const readDocument = useCallback(() => dispatch('inspect_retrieval_document', { project_id: projectId, id: documentId! }), [documentId, projectId]);
  const document = useResource(readDocument, fullDocument && !!documentId);
  return <article className="result-detail">
    <button className="text-button mobile-back" onClick={back}>‹ {t('back')}</button>
    <div className="document-kicker">{row.path ? <Code2 size={16} /> : <FileText size={16} />}{sourceKind && known(sourceKind)}</div>
    <h2><Highlight value={row.title} query={query} /></h2>
    {row.score != null && <p>{l('검색 점수', 'Search score')} {row.score.toPrecision(4)}</p>}
    {row.path && <p className="code-path">{row.path}{row.line ? `:${row.line}` : ''}</p>}
    <div className="button-row">
      {documentId && <button className="button secondary" onClick={() => projectId === activeProject ? openDocument(documentId) : setFullDocument(true)}>{t('openDocument')}</button>}
      {path && <button className="button secondary" onClick={() => setSource(true)}><Code2 size={16} />{t('sourceView')}</button>}
      {row.node_id && projectId === activeProject && <button className="button secondary" onClick={() => openGraph(row.node_id)}><Waypoints size={16} />{t('openGraph')}</button>}
    </div>
    {source && path && <SourcePreview projectId={projectId} path={path} line={row.line ?? row.source?.line} close={() => setSource(false)} />}
    {(row.graph_path?.length ?? 0) > 1 && <details>
      <summary>{l('그래프 연결 경로', 'Graph path')}</summary>
      <ol>{row.graph_path?.map((node, index) => <li key={node}>{row.graph_edges?.[index - 1]?.kind && <>{row.graph_edges[index - 1].kind} · </>}{node}</li>)}</ol>
    </details>}
    {row.field && <p>{row.field === 'title' ? l('제목 일치', 'Title match') : `${l('줄', 'Line')} ${row.line}`}</p>}
    {document.loading && fullDocument && <Loading />}
    <ErrorText error={document.error} onRetry={document.refresh} />
    {document.value ? <Markdown body={document.value.body} /> : row.field ? <pre className="source-snippet">
      {row.before?.join('\n')}{!!row.before?.length && '\n'}<mark>{row.body}</mark>{!!row.after?.length && '\n'}{row.after?.join('\n')}
    </pre> : row.path ? <pre className="source-snippet"><Highlight value={row.body ?? ''} query={query} /></pre> : <Markdown body={row.body ?? ''} />}
  </article>;
}

function SearchFeedback({ projectId, searchId, current }: { projectId: string; searchId: string; current?: RetrievalHit }) {
  const { t } = useLanguage();
  const { notice } = useActions();
  const [choice, setChoice] = useState<boolean>();
  const [pending, setPending] = useState(false);
  const vote = async (helpful: boolean) => {
    setPending(true);
    try {
      await dispatch('rate_retrieval_result', { project_id: projectId, search_id: searchId, helpful,
        document_id: helpful && current?.revision ? current.document_id : undefined,
        revision: helpful ? current?.revision : undefined,
      });
      setChoice(helpful);
    } catch (reason) { notice(errorMessage(reason), true); } finally { setPending(false); }
  };
  return <div className="search-vote">
    <button className="icon-button small" aria-label={t('resultHelpful')} title={t('resultHelpful')} aria-pressed={choice === true} disabled={pending} onClick={() => void vote(true)}><ThumbsUp size={14} /></button>
    <button className="icon-button small" aria-label={t('resultUnhelpful')} title={t('resultUnhelpful')} aria-pressed={choice === false} disabled={pending} onClick={() => void vote(false)}><ThumbsDown size={14} /></button>
  </div>;
}
