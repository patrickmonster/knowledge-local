import { useTabSession } from '../tabSession';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import cytoscape, { type Core, type StylesheetStyle } from 'cytoscape';
import { Crosshair, Focus, GitBranch, Maximize, Minimize, Minus, Plus, ScanSearch, Shuffle, Upload, Waypoints } from 'lucide-react';
import { dispatch, errorMessage, type GraphNode } from '../api';
import { Empty, ErrorText, Loading, useActions, useResource } from '../components/ui';
import { SourcePreview } from './SourcePreview';
import { useLanguage } from '../i18n';
import { useRetrievalLanguage, type RetrievalGraph, type RetrievalNode } from './retrievalApi';
import { ConceptEditor } from './ConceptEditor';
import { VectorMap } from './VectorMap';
import './retrieval.css';

const colors: Record<string, string> = { file: '#6480e1', symbol: '#9a7bde', document: '#499f9a', project: '#d38f46', module: '#d38f46', function: '#8e73df', class: '#e093a5' };
const kindColor = (kind: string) => colors[kind] ?? '#7694a8';
const layout = { name: 'cose', animate: false, padding: 36, nodeRepulsion: () => 8000 } as const;

export default function GraphView({ projectId, startNode, indexProject, isIndexing, dark, indexRevision, openDocument, onImport }: {
  projectId: string; startNode?: string; indexProject: () => void; isIndexing: boolean; dark: boolean; indexRevision?: string; openDocument: (id: string) => void; onImport: () => void;
}) {
  const { t, known } = useLanguage();
  const { notice } = useActions();
  const l = useRetrievalLanguage();
  const session = useTabSession();
  const saved = session?.snapshot.graph;
  const [view, setView] = useState(saved?.view ?? 'code');
  const [suggest, setSuggest] = useState(saved?.suggest ?? false);
  const [isolated, setIsolated] = useState(saved?.isolated ?? false);
  const [editingConcepts, setEditingConcepts] = useState<string>();
  const [importing, setImporting] = useState(false);
  const [search, setSearch] = useState(saved?.search ?? '');
  const [query, setQuery] = useState(saved?.query ?? '');
  const [center, setCenter] = useState(saved ? saved.center : startNode);
  const [depth, setDepth] = useState(saved?.depth ?? 2);
  const [scope, setScope] = useState(saved?.scope ?? '');
  const [edgeKind, setEdgeKind] = useState(saved?.edgeKind ?? '');
  const [source, setSource] = useState<{ path: string; line?: number }>();
  const [expanded, setExpanded] = useState(saved?.expanded ?? false);
  const [selectedId, setSelectedId] = useState(saved?.selected);
  useEffect(() => {
    session?.remember({ graph: { view, suggest, isolated, expanded, search, query, center, depth, scope, edgeKind, selected: selectedId } });
  }, [session, view, suggest, isolated, expanded, search, query, center, depth, scope, edgeKind, selectedId]);
  const [affected, setAffected] = useState<GraphNode[]>();
  const [impactError, setImpactError] = useState('');
  const [impactBusy, setImpactBusy] = useState(false);
  const graphNode = useRef<HTMLDivElement>(null);
  const cy = useRef<Core | undefined>(undefined);
  const impactRun = useRef(0);
  const read = useCallback((): Promise<RetrievalGraph> => {
    if (view === 'documents') return dispatch('get_document_graph', { project_id: projectId, query: query || undefined, center_id: center, depth, limit: 180, suggest, isolated });
    if (view === 'concepts') return dispatch('get_concept_graph', { project_id: projectId, concept_id: center, depth, limit: 180 });
    if (view === 'vectors') return Promise.resolve({ nodes: [], edges: [] });
    return dispatch('get_graph', { project_id: projectId, query: query || undefined, node_id: center, depth, limit: 180 });
  }, [center, depth, isolated, projectId, query, suggest, view]);
  const graph = useGraphResource(read, isIndexing, indexRevision);
  const nodeKinds = [...new Set(graph.value?.nodes.map((node) => node.kind) ?? [])].sort();
  const edgeKinds = [...new Set(graph.value?.edges.map((edge) => edge.kind) ?? [])].sort();
  const nodes = useMemo(() => (graph.value?.nodes ?? []).filter((node) => !scope || node.kind === scope), [graph.value, scope]);
  const edges = useMemo(() => {
    const ids = new Set(nodes.map((node) => node.id));
    return (graph.value?.edges ?? []).filter((edge) => ids.has(edge.source) && ids.has(edge.target) && (!edgeKind || edgeKind === edge.kind));
  }, [edgeKind, graph.value, nodes]);

  const selected = nodes.find(node => node.id === selectedId);
  const choose = useCallback((node?: GraphNode) => {
    impactRun.current += 1;
    setSelectedId(node?.id);
    setAffected(undefined);
    setImpactError('');
    setImpactBusy(false);
  }, []);
  useEffect(() => {
    const container = graphNode.current;
    if (!container || !nodes.length) return;
    const camera = session?.snapshot.viewport;
    const restore = camera && nodes.length === Object.keys(camera.positions).length &&
      nodes.every(node => Object.hasOwn(camera.positions, node.id));
    const instance = cytoscape({
      container,
      minZoom: 0.08,
      maxZoom: 3.5,
      selectionType: 'single',
      layout: restore ? { name: 'preset', positions: camera.positions, fit: false, pan: camera.pan, zoom: camera.zoom } : layout,
      elements: [
        ...nodes.map((node) => ({ group: 'nodes' as const, data: { ...node, color: kindColor(node.kind) } })),
        ...edges.map((edge, index) => ({ group: 'edges' as const, data: { ...edge, id: `edge-${index}` } })),
        ...(view === 'documents' && suggest ? graph.value?.suggestions ?? [] : []).filter((edge) =>
          nodes.some((node) => node.id === edge.source) && nodes.some((node) => node.id === edge.target))
          .map((edge, index) => ({ group: 'edges' as const, classes: 'suggested', data: { ...edge, id: `suggestion-${index}` } })),
      ],
      style: [
        { selector: 'node', style: { 'background-color': 'data(color)', width: 24, height: 24, label: 'data(label)', 'font-size': 10, color: dark ? '#dddfee' : '#343b54', 'text-valign': 'bottom', 'text-margin-y': 6, 'text-max-width': '100px', 'text-wrap': 'ellipsis', 'min-zoomed-font-size': 7 } },
        { selector: 'edge', style: { width: 1.2, 'line-color': dark ? '#55607c' : '#adb6ce', 'target-arrow-color': dark ? '#55607c' : '#adb6ce', 'target-arrow-shape': 'triangle', 'curve-style': 'bezier' } },
        { selector: 'node:selected', style: { 'border-width': 3, 'border-color': dark ? '#c6c4ff' : '#5353bc' } },
        { selector: 'edge.suggested', style: { 'line-style': 'dashed', 'line-color': '#a17be0', 'target-arrow-shape': 'none' } },
        { selector: '.affected', style: { 'border-width': 3, 'border-color': '#e19155' } },
      ] satisfies StylesheetStyle[],
    });
    cy.current = instance;
    const positions = () => Object.fromEntries(instance.nodes().map(node => [node.id(), { ...node.position() }]));
    let placed = positions();
    const saveViewport = () => {
      session?.remember({ viewport: { zoom: instance.zoom(), pan: { ...instance.pan() }, positions: placed } });
    };
    saveViewport();
    instance.on('viewport', saveViewport);
    instance.on('dragfree layoutstop', () => { placed = positions(); saveViewport(); });
    instance.on('tap', 'node', (event) => choose(event.target.data() as GraphNode));
    instance.on('tap', (event) => { if (event.target === instance) choose(); });
    const observer = new ResizeObserver(() => instance.resize());
    observer.observe(container);
    return () => { observer.disconnect(); instance.off('viewport', saveViewport); instance.destroy(); cy.current = undefined; };
  }, [choose, dark, edges, graph.value?.suggestions, nodes, session, suggest, view]);

  useEffect(() => {
    const instance = cy.current;
    if (!instance) return;
    instance.nodes().removeClass('affected').unselect();
    if (selected) instance.getElementById(selected.id).select();
    affected?.forEach((node) => instance.getElementById(node.id).addClass('affected'));
  }, [affected, selected, nodes, edges, dark]);

  const analyze = async (node: GraphNode) => {
    if (!selected) setSelectedId(node?.id);
    const run = ++impactRun.current;
    setImpactError('');
    setImpactBusy(true);
    try {
      const impact = await dispatch('analyze_impact', { project_id: projectId, node_id: node.id });
      if (impactRun.current !== run) return;
      const next = impact.impacted ?? impact.nodes ?? [...(impact.incoming ?? []), ...(impact.outgoing ?? [])];
      setAffected([...new Map(next.filter((target) => target.id !== node.id).map((node) => [node.id, node])).values()]);
    } catch (reason) {
      if (impactRun.current === run) setImpactError(errorMessage(reason));
    } finally {
      if (impactRun.current === run) setImpactBusy(false);
    }
  };
  const importGraph = async () => {
    setImporting(true);
    try {
      if (!await dispatch('import_graphify', { project_id: projectId })) return;
      graph.refresh();
      onImport();
      notice(t('graphImported'));
    } catch (reason) { notice(errorMessage(reason), true); } finally { setImporting(false); }
  };
  const reset = () => { setSearch(''); setQuery(''); setCenter(undefined); setScope(''); setEdgeKind(''); choose(); };
  const focus = (node: GraphNode) => { setQuery(''); setSearch(''); setScope(''); setEdgeKind(''); setCenter(node.id); choose(node); };
  const activeNode = (selected ?? nodes.find((node) => node.id === center)) as RetrievalNode | undefined;
  const conceptId = view === 'concepts' ? activeNode?.id : undefined;
  const readConcept = useCallback(() => dispatch('get_concept', { project_id: projectId, concept_id: conceptId! }), [conceptId, projectId]);
  const detail = useResource(readConcept, view === 'concepts' && !!activeNode);
  const readQueue = useCallback(() => dispatch('list_concept_queue', { project_id: projectId }), [projectId]);
  const queue = useResource(readQueue, view === 'concepts');
  const [linking, setLinking] = useState(false);
  const link = async (source: string, target: string) => {
    setLinking(true);
    try {
      await dispatch('link_documents', { project_id: projectId, id: source, target_id: target });
      graph.refresh();
      notice(l('문서를 연결했습니다.', 'Documents linked.'));
    } catch (reason) { notice(errorMessage(reason), true); }
    finally { setLinking(false); }
  };

  return <section className={`graph-page ${expanded ? 'graph-expanded' : ''}`}>
    <header className="page-heading"><div><h1>{t('graph')}</h1><p>{nodes.length.toLocaleString()} {t('nodes')} · {edges.length.toLocaleString()} {t('edges')}</p></div>
      <div className="button-row">
        <button className="button secondary" onClick={() => void importGraph()} disabled={isIndexing || importing}><Upload size={16} />{t(importing ? 'loading' : 'graphImport')}</button>
        <button className="button secondary" onClick={indexProject} disabled={isIndexing || importing}><GitBranch size={16} />{t(isIndexing ? 'indexing' : 'indexRun')}</button>
      </div></header>
    <div className="segmented" role="group" aria-label={l('그래프 보기', 'Graph view')}>
      {(['code', 'documents', 'concepts', 'vectors'] as const).map((item) => <button key={item} aria-pressed={view === item}
        onClick={() => { if (view !== item) { graph.clear(); reset(); setDepth(value => Math.min(value, item === 'concepts' ? 2 : item === 'documents' ? 3 : 4)); setView(item); } }}>
        {{ code: l('코드', 'Code'), documents: l('문서 관계', 'Document links'), concepts: l('개념', 'Concepts'), vectors: l('벡터', 'Vectors') }[item]}
      </button>)}
    </div>
    {view === 'vectors' ? <VectorMap projectId={projectId} openDocument={openDocument} /> : <>
    <div className="graph-controls">
      {view !== 'concepts' && <form className="filter" onSubmit={(event) => { event.preventDefault(); setCenter(undefined); choose(); setQuery(search.trim()); }}>
        <ScanSearch size={16} /><input value={search} onChange={(event) => setSearch(event.target.value)} placeholder={t('graphFilter')} aria-label={t('graphFilter')} />
        <button className="text-button" type="submit">{t('runSearch')}</button>
      </form>}
      {nodeKinds.length > 1 && <select value={scope} aria-label={t('nodeFilter')} onChange={(event) => { setScope(event.target.value); choose(); }}>
        <option value="">{t('nodeFilter')}</option>{nodeKinds.map((kind) => <option key={kind} value={kind}>{known(kind)}</option>)}
      </select>}
      {edgeKinds.length > 1 && <select value={edgeKind} aria-label={t('edgeFilter')} onChange={(event) => setEdgeKind(event.target.value)}>
        <option value="">{t('edgeFilter')}</option>{edgeKinds.map((kind) => <option key={kind} value={kind}>{known(kind)}</option>)}
      </select>}
      {view === 'documents' && <label><input type="checkbox" checked={suggest} onChange={(event) => setSuggest(event.target.checked)} /> {l('추천 연결', 'Link suggestions')}</label>}
      {view === 'documents' && <label><input type="checkbox" checked={isolated} onChange={(event) => {
        setIsolated(event.target.checked); setCenter(undefined); choose();
      }} /> {l('고립 문서만', 'Isolated documents only')}</label>}
      {view === 'documents' && graph.value && <span>{graph.value.isolated ?? 0} {l('고립 문서', 'isolated documents')}</span>}
      {view === 'concepts' && graph.value?.stats && <span>{l('추출', 'Extracted')} {graph.value.stats.extracted} · {l('변경', 'Stale')} {graph.value.stats.stale} · {l('미추출', 'Pending')} {graph.value.stats.pending}</span>}
      {graph.value?.truncated && <span>{l('그래프 일부 표시', 'Graph truncated')}</span>}
      {center && <label className="depth-select">{t('depth')} <select value={depth} onChange={(event) => setDepth(Number(event.target.value))}>
        {(view === 'concepts' ? [1, 2] : view === 'documents' ? [1, 2, 3] : [1, 2, 3, 4]).map((value) => <option key={value}>{value}</option>)}
      </select></label>}
      {(center || query) && <button className="button secondary compact" onClick={reset}>{t('showWholeGraph')}</button>}
    </div>
    {graph.error && <ErrorText error={graph.error} onRetry={graph.refresh} />}
    <div className="graph-main">
      <div className="graph-stage">
        <div className="graph-canvas" ref={graphNode} aria-label={t('graph')} />
        {graph.loading && !nodes.length && <div className="graph-message"><Loading /></div>}
        {!graph.loading && !graph.error && nodes.length === 0 && <div className="graph-message"><Empty icon={Waypoints}
          title={query || scope || center ? t('graphNoMatches') : t('graphEmpty')}
          description={query || scope || center ? undefined : t('graphHint')} /></div>}
        <div className="graph-tools">
          <button className="icon-button" disabled={!nodes.length} aria-label={t('zoomIn')} title={t('zoomIn')} onClick={() => { if (cy.current) cy.current.zoom(cy.current.zoom() * 1.25); }}><Plus size={16} /></button>
          <button className="icon-button" disabled={!nodes.length} aria-label={t('zoomOut')} title={t('zoomOut')} onClick={() => { if (cy.current) cy.current.zoom(cy.current.zoom() / 1.25); }}><Minus size={16} /></button>
          <button className="icon-button" disabled={!nodes.length} aria-label={t('fit')} title={t('fit')} onClick={() => cy.current?.fit(undefined, 36)}><Focus size={16} /></button>
          <button className="icon-button" disabled={!nodes.length} aria-label={t('autoLayout')} title={t('autoLayout')} onClick={() => cy.current?.layout(layout).run()}><Shuffle size={16} /></button>
          <button className="icon-button" aria-label={t(expanded ? 'exitFullScreen' : 'fullScreen')} title={t(expanded ? 'exitFullScreen' : 'fullScreen')} onClick={() => setExpanded(!expanded)}>{expanded ? <Minimize size={16} /> : <Maximize size={16} />}</button>
        </div>
        {nodeKinds.length > 0 && <div className="graph-legend">{nodeKinds.map((kind) => <span key={kind}><i style={{ backgroundColor: kindColor(kind) }} />{known(kind)}</span>)}</div>}
      </div>
      <aside className="graph-detail">
        <h2>{t('nodeDetail')}</h2>
        {activeNode ? <>
          <span className="chip">{known(activeNode.kind)}</span><h3>{activeNode.label}</h3>
          {activeNode.path && <p className="code-path">{activeNode.path}{activeNode.line ? `:${activeNode.line}` : ''}</p>}
          {activeNode.path && <button className="button secondary" onClick={() => setSource({ path: activeNode.path!, line: activeNode.line })}>{t('sourceView')}</button>}
          {activeNode.document_id && <button className="button secondary" onClick={() => openDocument(activeNode.document_id!)}>{t('openDocument')}</button>}
          {view === 'documents' && activeNode.document_id && <button className="button secondary" onClick={() => setEditingConcepts(activeNode.document_id)}>{l('문서 개념 편집', 'Edit document concepts')}</button>}
          <button className="button secondary" onClick={() => focus(activeNode)}><Crosshair size={15} />{t('focusNode')}</button>
          {view === 'code' && <button className="button secondary" disabled={impactBusy} onClick={() => void analyze(activeNode)}>{t(impactBusy ? 'loading' : 'impact')}</button>}
          {view === 'documents' && suggest && <ul>{graph.value?.suggestions?.filter((item) => item.source === activeNode.id || item.target === activeNode.id).map((item) => {
            const other = nodes.find((node) => node.id === (item.source === activeNode.id ? item.target : item.source));
            return <li key={other?.id ?? item.target}>
              {other && <button className="text-button" onClick={() => choose(other)}>{other.label}</button>} · {item.similarity.toFixed(2)}
              <button className="text-button" disabled={linking} onClick={() => void link(item.source, item.target)}>{l('관련 문서로 연결', 'Link as related')}</button>
            </li>;
          })}</ul>}
          {view === 'concepts' && detail.value?.id === activeNode.id && <>
            {detail.value.description && <p>{detail.value.description}</p>}
            <ul>{detail.value.sources?.map((item, index) => <li key={`${item.document_id}:${index}`}>
              <button className="text-button" onClick={() => openDocument(item.document_id)}>{item.title}</button>
              {item.stale && <strong> · {l('이전 버전', 'Stale')}</strong>}
              {item.evidence && <p>{item.evidence}</p>}
            </li>)}</ul>
            <ul>{detail.value.relations.map((edge, index) => <li key={index}>
              {edge.source} → {edge.target} · {edge.kind}
              {edge.sources.map((item) => <p key={item.document_id}><button className="text-button" onClick={() => openDocument(item.document_id)}>{item.title}</button>{item.evidence && <> · {item.evidence}</>}{item.stale && <> · {l('이전 버전', 'Stale')}</>}</p>)}
            </li>)}</ul>
          </>}
          <ErrorText error={view === 'concepts' ? detail.error : impactError} />
          {affected && <div className="affected-nodes">{affected.length === 0 ? <p className="muted">{t('noImpact')}</p> : affected.map((node) =>
            <button className="text-button" key={node.id} onClick={() => focus(node)}>{node.label}</button>)}</div>}
        </> : <p className="muted">{t('selectNode')}</p>}
        {view === 'concepts' && <details className="graph-node-list"><summary>{l('개념 추출 대기열', 'Concept extraction queue')}</summary>
          <ErrorText error={queue.error} onRetry={queue.refresh} />
          {queue.value?.map((item) => <button className="text-button" key={item.id} onClick={() => setEditingConcepts(item.id)}>
            {item.title} · {item.extracted_revision == null ? l('미추출', 'Pending') : l('변경됨', 'Stale')}
          </button>)}
        </details>}
        {editingConcepts && (view === 'documents' || view === 'concepts') &&
          <ConceptEditor key={editingConcepts} projectId={projectId} documentId={editingConcepts}
            close={() => setEditingConcepts(undefined)} saved={() => {
              setEditingConcepts(undefined); graph.refresh(); queue.refresh(); detail.refresh();
            }} />}
        {nodes.length > 0 && <details className="graph-node-list"><summary>{t('nodes')} ({nodes.length})</summary>
          {nodes.map((node) => <button className="text-button" key={node.id} onClick={() => choose(node)}>{node.label}</button>)}
        </details>}
      </aside>
    </div></>}
    {source && <SourcePreview projectId={projectId} path={source.path} line={source.line} close={() => setSource(undefined)} />}
  </section>;
}

function useGraphResource<T>(read: () => Promise<T>, indexing: boolean, indexRevision?: string) {
  const [value, setValue] = useState<T>();
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(true);
  const [generation, setGeneration] = useState(0);
  useEffect(() => {
    let current = true;
    setLoading(true);
    setError('');
    read().then(
      (result) => { if (current) setValue(result); },
      (reason) => { if (current) setError(errorMessage(reason)); },
    ).finally(() => { if (current) setLoading(false); });
    return () => { current = false; };
  }, [generation, indexRevision, indexing, read]);
  return { value, error, loading, clear: () => setValue(undefined), refresh: () => setGeneration((item) => item + 1) };
}
