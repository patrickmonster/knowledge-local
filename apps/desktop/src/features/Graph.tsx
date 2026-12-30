import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import cytoscape, { type Core, type StylesheetStyle } from 'cytoscape';
import { Crosshair, Focus, GitBranch, Maximize, Minimize, Minus, Plus, ScanSearch, Shuffle, Upload, Waypoints } from 'lucide-react';
import { dispatch, errorMessage, type GraphNode } from '../api';
import { Empty, ErrorText, Loading, useActions } from '../components/ui';
import { SourcePreview } from './SourcePreview';
import { useLanguage } from '../i18n';

const colors: Record<string, string> = { file: '#6480e1', symbol: '#9a7bde', document: '#499f9a', project: '#d38f46', module: '#d38f46', function: '#8e73df', class: '#e093a5' };
const kindColor = (kind: string) => colors[kind] ?? '#7694a8';
const layout = { name: 'cose', animate: false, padding: 36, nodeRepulsion: () => 8000 } as const;

export default function GraphView({ projectId, startNode, indexProject, isIndexing, dark, indexRevision, openDocument, onImport }: {
  projectId: string; startNode?: string; indexProject: () => void; isIndexing: boolean; dark: boolean; indexRevision?: string; openDocument: (id: string) => void; onImport: () => void;
}) {
  const { t, known } = useLanguage();
  const { notice } = useActions();
  const [importing, setImporting] = useState(false);
  const [search, setSearch] = useState('');
  const [query, setQuery] = useState('');
  const [center, setCenter] = useState(startNode);
  const [depth, setDepth] = useState(2);
  const [scope, setScope] = useState('');
  const [edgeKind, setEdgeKind] = useState('');
  const [source, setSource] = useState<{ path: string; line?: number }>();
  const [expanded, setExpanded] = useState(false);
  const [selected, setSelected] = useState<GraphNode>();
  const [affected, setAffected] = useState<GraphNode[]>();
  const [impactError, setImpactError] = useState('');
  const [impactBusy, setImpactBusy] = useState(false);
  const graphNode = useRef<HTMLDivElement>(null);
  const cy = useRef<Core | undefined>(undefined);
  const impactRun = useRef(0);
  const read = useCallback(() => dispatch('get_graph', { project_id: projectId, query: query || undefined, node_id: center, depth, limit: 180 }), [center, depth, projectId, query]);
  const graph = useGraphResource(read, isIndexing, indexRevision);
  const nodeKinds = [...new Set(graph.value?.nodes.map((node) => node.kind) ?? [])].sort();
  const edgeKinds = [...new Set(graph.value?.edges.map((edge) => edge.kind) ?? [])].sort();
  const nodes = useMemo(() => (graph.value?.nodes ?? []).filter((node) => !scope || node.kind === scope), [graph.value, scope]);
  const edges = useMemo(() => {
    const ids = new Set(nodes.map((node) => node.id));
    return (graph.value?.edges ?? []).filter((edge) => ids.has(edge.source) && ids.has(edge.target) && (!edgeKind || edgeKind === edge.kind));
  }, [edgeKind, graph.value, nodes]);

  const choose = useCallback((node?: GraphNode) => {
    impactRun.current += 1;
    setSelected(node);
    setAffected(undefined);
    setImpactError('');
    setImpactBusy(false);
  }, []);
  useEffect(() => {
    const container = graphNode.current;
    if (!container || !nodes.length) return;
    const instance = cytoscape({
      container,
      minZoom: 0.08,
      maxZoom: 3.5,
      selectionType: 'single',
      layout,
      elements: [
        ...nodes.map((node) => ({ group: 'nodes' as const, data: { ...node, color: kindColor(node.kind) } })),
        ...edges.map((edge, index) => ({ group: 'edges' as const, data: { ...edge, id: `edge-${index}` } })),
      ],
      style: [
        { selector: 'node', style: { 'background-color': 'data(color)', width: 24, height: 24, label: 'data(label)', 'font-size': 10, color: dark ? '#dddfee' : '#343b54', 'text-valign': 'bottom', 'text-margin-y': 6, 'text-max-width': '100px', 'text-wrap': 'ellipsis', 'min-zoomed-font-size': 7 } },
        { selector: 'edge', style: { width: 1.2, 'line-color': dark ? '#55607c' : '#adb6ce', 'target-arrow-color': dark ? '#55607c' : '#adb6ce', 'target-arrow-shape': 'triangle', 'curve-style': 'bezier' } },
        { selector: 'node:selected', style: { 'border-width': 3, 'border-color': dark ? '#c6c4ff' : '#5353bc' } },
        { selector: '.affected', style: { 'border-width': 3, 'border-color': '#e19155' } },
      ] satisfies StylesheetStyle[],
    });
    cy.current = instance;
    instance.on('tap', 'node', (event) => choose(event.target.data() as GraphNode));
    instance.on('tap', (event) => { if (event.target === instance) choose(); });
    const observer = new ResizeObserver(() => instance.resize());
    observer.observe(container);
    return () => { observer.disconnect(); instance.destroy(); cy.current = undefined; };
  }, [choose, dark, edges, nodes]);

  useEffect(() => {
    const instance = cy.current;
    if (!instance) return;
    instance.nodes().removeClass('affected').unselect();
    if (selected) instance.getElementById(selected.id).select();
    affected?.forEach((node) => instance.getElementById(node.id).addClass('affected'));
  }, [affected, selected, nodes, edges, dark]);

  const analyze = async (node: GraphNode) => {
    if (!selected) setSelected(node);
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
  const activeNode = selected ?? nodes.find((node) => node.id === center);

  return <section className={`graph-page ${expanded ? 'graph-expanded' : ''}`}>
    <header className="page-heading"><div><h1>{t('graph')}</h1><p>{nodes.length.toLocaleString()} {t('nodes')} · {edges.length.toLocaleString()} {t('edges')}</p></div>
      <div className="button-row">
        <button className="button secondary" onClick={() => void importGraph()} disabled={isIndexing || importing}><Upload size={16} />{t(importing ? 'loading' : 'graphImport')}</button>
        <button className="button secondary" onClick={indexProject} disabled={isIndexing || importing}><GitBranch size={16} />{t(isIndexing ? 'indexing' : 'indexRun')}</button>
      </div></header>
    <div className="graph-controls">
      <form className="filter" onSubmit={(event) => { event.preventDefault(); setCenter(undefined); choose(); setQuery(search.trim()); }}>
        <ScanSearch size={16} /><input value={search} onChange={(event) => setSearch(event.target.value)} placeholder={t('graphFilter')} aria-label={t('graphFilter')} />
        <button className="text-button" type="submit">{t('runSearch')}</button>
      </form>
      {nodeKinds.length > 1 && <select value={scope} aria-label={t('nodeFilter')} onChange={(event) => { setScope(event.target.value); choose(); }}>
        <option value="">{t('nodeFilter')}</option>{nodeKinds.map((kind) => <option key={kind} value={kind}>{known(kind)}</option>)}
      </select>}
      {edgeKinds.length > 1 && <select value={edgeKind} aria-label={t('edgeFilter')} onChange={(event) => setEdgeKind(event.target.value)}>
        <option value="">{t('edgeFilter')}</option>{edgeKinds.map((kind) => <option key={kind} value={kind}>{known(kind)}</option>)}
      </select>}
      {center && <label className="depth-select">{t('depth')} <select value={depth} onChange={(event) => setDepth(Number(event.target.value))}>
        {[1, 2, 3, 4].map((value) => <option key={value}>{value}</option>)}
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
          <button className="button secondary" onClick={() => focus(activeNode)}><Crosshair size={15} />{t('focusNode')}</button>
          <button className="button secondary" disabled={impactBusy} onClick={() => void analyze(activeNode)}>{t(impactBusy ? 'loading' : 'impact')}</button>
          <ErrorText error={impactError} />
          {affected && <div className="affected-nodes">{affected.length === 0 ? <p className="muted">{t('noImpact')}</p> : affected.map((node) =>
            <button className="text-button" key={node.id} onClick={() => focus(node)}>{node.label}</button>)}</div>}
        </> : <p className="muted">{t('selectNode')}</p>}
        {nodes.length > 0 && <details className="graph-node-list"><summary>{t('nodes')} ({nodes.length})</summary>
          {nodes.map((node) => <button className="text-button" key={node.id} onClick={() => choose(node)}>{node.label}</button>)}
        </details>}
      </aside>
    </div>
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
  return { value, error, loading, refresh: () => setGeneration((item) => item + 1) };
}
