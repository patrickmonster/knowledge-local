import { useCallback, useState } from 'react';
import { ChartNoAxesCombined, GitFork } from 'lucide-react';
import { dispatch, errorMessage, type Project } from '../api';
import { ErrorText, Loading, Modal, useActions, useExternalChanges, useResource } from '../components/ui';
import { useLanguage } from '../i18n';
import './project-tools.css';

type ProjectKey = { project_id: string };
type Repository = ProjectKey & { repository: string };
type Upstream = ProjectKey & { upstream_id: string };
type Count = { label: string; count: number };
type Daily = { day: string; calls: number; views: number; searches: number; documents: number };
type UsageReport = {
  daily: Daily[]; tools: Count[]; documents: Count[]; misses: Count[]; query_logging: boolean;
  todos: { total: number; completed: number; average_days: number | null; backlog: Count[] };
};

declare module '../api' {
  interface Operations {
    add_project_repository: [Repository, unknown];
    remove_project_repository: [Repository, unknown];
    connect_github: [Repository, Project];
    import_github_issues: [ProjectKey & { page: number }, { created: number; skipped: number }];
    check_task_deployments: [ProjectKey, { checked: number; updated: number; failed: number }];
    list_project_upstreams: [ProjectKey, Pick<Project, 'id' | 'name'>[]];
    request_project_upstream: [Upstream, unknown];
    remove_project_upstream: [Upstream, unknown];
    create_upstream_issue: [Upstream & { title: string; body: string }, unknown];
    get_usage_stats: [ProjectKey & { days: number }, UsageReport];
  }
}

export function ProjectTools({ project, refresh }: { project: Project; refresh: () => void }) {
  const { language, t } = useLanguage();
  const ko = language === 'ko';
  const { notice } = useActions();
  const [expanded, setExpanded] = useState(false);
  const [repository, setRepository] = useState('');
  const [github, setGithub] = useState('');
  const [page, setPage] = useState(1);
  const [upstream, setUpstream] = useState('');
  const [target, setTarget] = useState('');
  const [title, setTitle] = useState('');
  const [body, setBody] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const project_id = project.id;
  const projects = useResource(useCallback(() => dispatch('list_projects', {}), []), expanded);
  const sources = useResource(useCallback(() => dispatch('list_project_upstreams', { project_id }), [project_id]), expanded);
  useExternalChanges(sources.refresh);
  const available = projects.value?.filter(p => p.id !== project_id && !sources.value?.some(s => s.id === p.id));
  const connected = project.metadata?.github_repository;
  async function save(run: () => Promise<unknown>) {
    if (busy) return;
    setBusy(true);
    setError('');
    try {
      const message = await run();
      refresh();
      sources.refresh();
      notice(typeof message === 'string' ? message : t('saved'));
    } catch (e) { setError(errorMessage(e)); }
    finally { setBusy(false); }
  }

  return <details className="settings-card project-tools" onToggle={event => setExpanded(event.currentTarget.open)}>
    <summary><GitFork size={16} />{ko ? '저장소 및 프로젝트 연결' : 'Repositories and project connections'}</summary>
    <ErrorText error={error || sources.error || projects.error} />
    <fieldset disabled={busy}>
      <legend>{ko ? '추가 Git 저장소' : 'Additional Git repositories'}</legend>
      {project.repositories?.map(repo => <div className="setting-row" key={repo}><code>{repo}</code>
        <button className="text-button" onClick={() => void save(() => dispatch('remove_project_repository', { project_id, repository: repo }))}>{ko ? '해제' : 'Remove'}</button>
      </div>)}
      <form onSubmit={event => { event.preventDefault(); void save(async () => {
        await dispatch('add_project_repository', { project_id, repository });
        setRepository('');
      }); }}>
        <input aria-label="Git remote" placeholder="git@github.com:owner/repo.git" required value={repository} onChange={e => setRepository(e.target.value)} />
        <button className="button secondary">{ko ? '추가' : 'Add'}</button>
      </form>
    </fieldset>
    <fieldset disabled={busy}>
      <legend>{ko ? '상위 프로젝트' : 'Upstream projects'}</legend>
      <p>{ko ? '작업을 시작하면 상위 프로젝트의 활성 아키텍처·명세와 공통설계 또는 공통정책 태그가 있는 문서를 우선 참고합니다.' : 'Tasks reference active architecture and specification documents and documents tagged shared-design or shared-policy.'}</p>
      {sources.value?.map(source => <div className="setting-row" key={source.id}><strong>{source.name}</strong>
        <div className="button-row">
          <button className="text-button" onClick={() => { setTarget(source.id); setTitle(''); setBody(''); setError(''); }}>{ko ? '질의 등록' : 'Ask a question'}</button>
          <button className="text-button" onClick={() => void save(() => dispatch('remove_project_upstream', { project_id, upstream_id: source.id }))}>{ko ? '해제' : 'Disconnect'}</button>
        </div></div>)}
      <form onSubmit={event => { event.preventDefault(); void save(async () => {
        await dispatch('request_project_upstream', { project_id, upstream_id: upstream });
        setUpstream('');
      }); }}>
        <select value={upstream} required aria-label={ko ? '상위 프로젝트' : 'Upstream project'} onChange={e => setUpstream(e.target.value)}>
          <option value="">{ko ? '작업에 참고할 프로젝트 선택' : 'Select a project for task context'}</option>
          {available?.map(p => <option value={p.id} key={p.id}>{p.name} · {p.path}</option>)}
        </select>
        <button className="button secondary" disabled={!upstream}>{ko ? '연결' : 'Connect'}</button>
      </form>
    </fieldset>
    <fieldset disabled={busy}>
      <legend>GitHub</legend>
      <p>{ko ? '연결한 저장소의 PR을 10분마다 확인합니다. 비공개 저장소는 GitHub CLI 로그인이 필요합니다.' : 'Checks pull requests every 10 minutes. Sign in with GitHub CLI for private repositories.'}</p>
      {connected ? <>
        <div className="setting-row"><code>{connected}</code>
          <button className="text-button" onClick={() => void save(() => dispatch('connect_github', { project_id, repository: '' }))}>{ko ? '해제' : 'Disconnect'}</button>
        </div>
        <div className="button-row">
          <label>{ko ? '페이지' : 'Page'} <input type="number" min={1} max={10000} value={page} onChange={e => setPage(Math.max(1, +e.target.value))} /></label>
          <button className="button secondary" onClick={() => void save(async () => {
            const r = await dispatch('import_github_issues', { project_id, page });
            return ko ? `이슈 ${r.created}개 추가 · 중복 ${r.skipped}개` : `${r.created} imported · ${r.skipped} duplicates`;
          })}>{ko ? '이슈 가져오기' : 'Import issues'}</button>
          <button className="button secondary" onClick={() => void save(async () => {
            const r = await dispatch('check_task_deployments', { project_id });
            return ko ? `PR ${r.checked}개 확인 · 변경 ${r.updated} · 실패 ${r.failed}` : `${r.checked} checked · ${r.updated} updated · ${r.failed} failed`;
          })}>{ko ? 'PR 상태 확인' : 'Check pull requests'}</button>
        </div>
      </> : <form onSubmit={e => { e.preventDefault(); void save(() => dispatch('connect_github', { project_id, repository: github })); }}>
        <input value={github} required aria-label="GitHub" placeholder="owner/repo" onChange={e => setGithub(e.target.value)} />
        <button className="button secondary">{ko ? '연결' : 'Connect'}</button>
      </form>}
    </fieldset>
    {target && <Modal title={ko ? '상위 프로젝트에 질의' : 'Ask upstream'} onClose={() => setTarget('')}>
      <label className="field">{t('title')}<input value={title} onChange={e => setTitle(e.target.value)} /></label>
      <label className="field">{t('body')}<textarea rows={6} value={body} onChange={e => setBody(e.target.value)} /></label>
      <ErrorText error={error} />
      <div className="modal-actions"><button className="button primary" disabled={busy || !title.trim() || !body.trim()} onClick={() => void save(async () => {
        await dispatch('create_upstream_issue', { project_id, upstream_id: target, title, body });
        setTarget('');
      })}>{t('save')}</button></div>
    </Modal>}
  </details>;
}

function Ranking({ title, rows }: { title: string; rows: Count[] }) {
  const max = Math.max(1, ...rows.map(r => r.count));
  return <div className="usage-ranking"><h3>{title}</h3>
    {!rows.length && <span>—</span>}
    {rows.map((row, i) => <div key={i}><span title={row.label}>{row.label}</span>
      <meter value={row.count} max={max} /><strong>{row.count}</strong></div>)}
  </div>;
}

export function Usage({ projectId }: { projectId: string }) {
  const { language } = useLanguage();
  const ko = language === 'ko';
  const [expanded, setExpanded] = useState(false);
  const [days, setDays] = useState(30);
  const [metric, setMetric] = useState<Exclude<keyof Daily, 'day'>>('calls');
  const report = useResource(useCallback(() => dispatch('get_usage_stats', { project_id: projectId, days }), [projectId, days]), expanded);
  useExternalChanges(report.refresh);
  const data = report.value;
  const todos = data?.todos;
  const metrics = { calls: ko ? 'MCP 호출' : 'MCP calls', views: ko ? '문서 열람' : 'Document views', searches: ko ? '검색' : 'Searches', documents: ko ? '새 문서' : 'New documents' };
  const max = Math.max(...(data?.daily.map(day => day[metric]) ?? []), 1);
  return <details className="settings-card project-tools" onToggle={event => setExpanded(event.currentTarget.open)}>
    <summary><ChartNoAxesCombined size={16} />{ko ? '사용 통계' : 'Usage'}</summary>
    <ErrorText error={report.error} onRetry={report.refresh} />
    {report.loading && <Loading />}
    {data && todos && <>
      <div className="setting-row wrap">
        <div className="button-row">
          {Object.entries(metrics).map(([key, label]) => <button key={key} className={key === metric ? 'button primary compact' : 'button secondary compact'}
            onClick={() => setMetric(key as typeof metric)}>{label} {data.daily.reduce((sum, d) => sum + d[key as typeof metric], 0)}</button>)}
        </div>
        <select aria-label={ko ? '기간' : 'Period'} value={days} onChange={e => setDays(+e.target.value)}>
          {[7, 30, 90].map(n => <option key={n} value={n}>{n}{ko ? '일' : ' days'}</option>)}
        </select>
      </div>
      <div className="usage-chart" role="img" aria-label={metrics[metric]}>
        {data.daily.map(day => <div key={day.day} title={`${day.day} · ${day[metric]}`}><i style={{ height: `${100 * day[metric] / max}%` }} /></div>)}
      </div>
      <div className="usage-dates"><span>{data.daily[0]?.day}</span><span>{data.daily.at(-1)?.day}</span></div>
      <div className="dashboard-grid">
        <Ranking title={metrics.calls} rows={data.tools} />
        <Ranking title={metrics.views} rows={data.documents} />
        <Ranking title={data.query_logging ? (ko ? '결과가 없는 검색어' : 'Queries with no results') : (ko ? '검색어 기록 꺼짐' : 'Query logging off')} rows={data.misses} />
        <Ranking title={ko ? '우선순위별 미완료' : 'Backlog by priority'} rows={todos.backlog} />
      </div>
      <p>{ko ? '전체 할 일 완료율' : 'Overall completion'} {todos.total ? Math.round(100 * todos.completed / todos.total) + '%' : '—'} ({todos.completed}/{todos.total})
        {' · '}{ko ? '평균 소요 기간' : 'Mean duration'} {todos.average_days ?? '—'}{ko ? '일' : ' days'}</p>
    </>}
  </details>;
}
