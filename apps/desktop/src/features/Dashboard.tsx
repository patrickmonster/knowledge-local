import { useCallback, useState } from 'react';
import { Database, Download, FileCode2, FileText, FolderOpen, GitBranch, Pause, Play, Square, Upload, Waypoints, type LucideIcon } from 'lucide-react';
import { dispatch, errorMessage, type IndexStatus, type Project } from '../api';
import { ErrorText, Loading, useActions, useExternalChanges, useResource } from '../components/ui';
import { useLanguage } from '../i18n';
import { ProjectTools, Usage } from './ProjectTools';
import { QualityReportCard } from './QualityReport';

export function Dashboard({ project, index, indexing, indexError, runIndex, openDocument, openDecision, openGraph, openDocuments, onImport, controlIndex }: {
  project: Project; index?: IndexStatus | null; indexing: boolean; indexError: string; runIndex: () => void;
  openDocument: (id: string) => void; openDecision: (id: string) => void; openGraph: () => void; openDocuments: () => void; onImport: () => void; controlIndex: (op: 'pause_index' | 'cancel_index' | 'resume_index') => Promise<void>;
}) {
  const { t, date, language } = useLanguage();
  const { confirm, notice } = useActions();
  const [indexPending, setIndexPending] = useState(false);
  const [pending, setPending] = useState(false);
  const [projectError, setProjectError] = useState('');
  const read = useCallback(() => dispatch('list_documents', { project_id: project.id, limit: 8 }), [project.id]);
  const recent = useResource(read);
  const readProject = useCallback(() => dispatch('get_project', { project_id: project.id }), [project.id]);
  const details = useResource(readProject);
  const readStats = useCallback(() => dispatch('get_search_stats', { project_id: project.id }), [project.id]);
  const stats = useResource(readStats);
  useExternalChanges(() => { recent.refresh(); details.refresh(); stats.refresh(); });
  const data = details.value ?? project;
  const branch = data.branch || data.git_branch;
  const remote = data.remote_url || data.git_remote;
  const indexState = index?.state ?? index?.status;
  const busy = ['running', 'indexing', 'queued'].includes(indexState ?? '');
  const paused = indexState === 'paused';
  const stateMessage = indexState === 'failed' ? 'indexError'
    : indexState === 'cancelled' ? 'indexCancelled'
      : paused ? 'indexPaused' : indexState === 'queued' ? 'indexQueued'
        : busy || indexing ? 'indexing' : indexState === 'ready' || index?.updated_at || index?.indexed_at ? 'indexReady' : 'indexEmpty';
  const operateIndex = async (op: 'pause_index' | 'cancel_index' | 'resume_index') => {
    setIndexPending(true);
    try { await controlIndex(op); } finally { setIndexPending(false); }
  };
  const cards: { icon: LucideIcon; label: 'files' | 'symbols' | 'nodes' | 'edges'; value?: number; action?: () => void }[] = [
    { icon: FileCode2, label: 'files', value: index?.files },
    { icon: Database, label: 'symbols', value: index?.symbols },
    { icon: Waypoints, label: 'nodes', value: index?.nodes, action: openGraph },
    { icon: GitBranch, label: 'edges', value: index?.edges, action: openGraph },
  ];

  const projectAction = async (action: 'export_project' | 'import_project' | 'sync_guides', markdown = false) => {
    if (pending) return;
    if (action === 'sync_guides' && !await confirm({ title: t('guideSync'), description: t('guideSyncHint'), action: t('guideSync') })) return;
    setPending(true);
    setProjectError('');
    try {
      const args = { project_id: project.id };
      if (action === 'export_project') {
        const path = await dispatch(action, { ...args, markdown });
        if (path) notice(path);
      } else if (action === 'import_project') {
        if (await dispatch(action, { ...args, language })) {
          onImport();
          notice(t('saved'));
        }
      } else {
        const updated = await dispatch(action, args);
        notice(updated.files.length ? updated.files.join(', ') : t('saved'));
      }
    } catch (reason) { setProjectError(errorMessage(reason)); } finally { setPending(false); }
  };

  return <div className="page-scroll"><main className="content-container dashboard">
    <header className="page-heading"><div><p className="page-eyebrow">{t('dashboard')}</p><h1>{project.name}</h1><p>{t('dashboardIntro')}</p></div>
      <button className="button primary" disabled={indexing || paused} onClick={runIndex}><GitBranch size={16} />{t(indexing ? 'indexing' : 'indexRun')}</button></header>
    <ErrorText error={indexError} onRetry={runIndex} />
    <div className="index-status">
      <div><strong>{t('index')}</strong><span>{t(stateMessage)}</span></div>
      {busy && <progress max={100} value={index?.progress} aria-label={t('index')} />}
      <div className="button-row">
        {busy && <button className="button secondary compact" disabled={indexPending} onClick={() => void operateIndex('pause_index')}><Pause size={14} />{t('indexPause')}</button>}
        {paused && <button className="button secondary compact" disabled={indexPending} onClick={() => void operateIndex('resume_index')}><Play size={14} />{t('indexResume')}</button>}
        {(busy || paused) && <button className="button secondary compact" disabled={indexPending} onClick={() => void operateIndex('cancel_index')}><Square size={13} />{t('indexCancel')}</button>}
      </div>
    </div>
    <div className="stat-grid">{cards.map(({ icon: Icon, label, value, action }) => action
      ? <button className="stat-card" key={label} onClick={action}><Icon size={18} /><span>{t(label)}</span><strong>{value?.toLocaleString() ?? '—'}</strong></button>
      : <div className="stat-card" key={label}><Icon size={18} /><span>{t(label)}</span><strong>{value?.toLocaleString() ?? '—'}</strong></div>)}</div>
    <div className="dashboard-grid">
      <section className="settings-card">
        <div className="detail-head"><h2><FileText size={17} />{t('recentDocuments')}</h2><button className="text-button" onClick={openDocuments}>{t('all')}</button></div>
        {recent.loading && <Loading />}
        <ErrorText error={recent.error} onRetry={recent.refresh} />
        {!recent.loading && !recent.error && !recent.value?.length && <p className="list-empty">{t('noDocuments')}</p>}
        {recent.value?.slice(0, 8).map((item) => <button className="record-row" key={item.id} onClick={() => openDocument(item.id)}>
          <FileText size={16} className="record-icon" /><span className="record-row-content"><strong>{item.title}</strong><small>{date(item.updated_at)}</small></span>
        </button>)}
      </section>
      <section className="settings-card project-details">
        <h2><FolderOpen size={17} />{t('projectInfo')}</h2>
        <ErrorText error={details.error} onRetry={details.refresh} />
        {data.description && <p>{data.description}</p>}
        <dl>
          <dt>{t('projectPath')}</dt><dd><code>{project.path}</code></dd>
          {branch && <><dt>{t('branch')}</dt><dd><code>{branch}</code></dd></>}
          {remote && <><dt>{t('remote')}</dt><dd><code>{remote}</code></dd></>}
          <dt>{t('index')}</dt><dd>{indexing ? t('indexing') : index?.updated_at || index?.indexed_at ? date(index.updated_at ?? index.indexed_at) : t('indexEmpty')}</dd>
        </dl>
      </section>
    </div>
    {stats.value && <section className="settings-card">
      <h2>{t('searchStats')}</h2>
      <dl className="search-stats">
        <div><dt>{t('searchCount')}</dt><dd>{stats.value.searches.toLocaleString()}</dd></div>
        <div><dt>{t('searchFailedCount')}</dt><dd>{stats.value.failed.toLocaleString()}</dd></div>
        <div><dt>{t('helpfulCount')}</dt><dd>{stats.value.helpful.toLocaleString()}</dd></div>
        <div><dt>{t('searchAvgMs')}</dt><dd>{stats.value.avg_ms?.toLocaleString(undefined, { maximumFractionDigits: 1 }) ?? '—'} ms</dd></div>
        <div><dt>{t('searchP95Ms')}</dt><dd>{stats.value.p95_ms?.toLocaleString(undefined, { maximumFractionDigits: 1 }) ?? '—'} ms</dd></div>
      </dl>
    </section>}
    <Usage key={project.id} projectId={project.id} />
    <ProjectTools project={data} refresh={details.refresh} />
    <QualityReportCard projectId={project.id} openDocument={openDocument} openDecision={openDecision} />
    <section className="settings-card">
      <h2>{t('projectTransfer')}</h2>
      <ErrorText error={projectError} />
      <div className="setting-row wrap">
        <p>{t('importProjectHint')}</p><div className="button-row">
          <button className="button secondary" disabled={pending} onClick={() => void projectAction('export_project')}><Download size={16} />{t('exportProject')}</button>
          <button className="button secondary" disabled={pending} onClick={() => void projectAction('export_project', true)}><Download size={16} />Markdown ZIP</button>
          <button className="button secondary" disabled={pending} onClick={() => void projectAction('import_project')}><Upload size={16} />{t('importProject')}</button>
        </div>
      </div>
      <div className="setting-row wrap"><p>{t('guideSyncHint')}</p>
        <button className="button secondary" disabled={pending} onClick={() => void projectAction('sync_guides')}>{t('guideSync')}</button>
      </div>
    </section>
  </main></div>;
}
