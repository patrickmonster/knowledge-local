import { useCallback } from 'react';
import { dispatch } from '../api';
import { ErrorText, useResource } from '../components/ui';
import { useLanguage } from '../i18n';

export function TaskProjects({ projectId, selected, onChange, disabled }: {
  projectId: string; selected: string[]; onChange: (ids: string[]) => void; disabled: boolean;
}) {
  const ko = useLanguage().language === 'ko';
  const projects = useResource(useCallback(async () => {
    const [all, parents] = await Promise.all([
      dispatch('list_projects', {}),
      dispatch('list_project_upstreams', { project_id: projectId }),
    ]);
    return all.filter(p => p.id !== projectId && !parents.some(parent => parent.id === p.id));
  }, [projectId]));
  if (projects.error) return <ErrorText error={projects.error} onRetry={projects.refresh} />;
  if (!projects.value?.length) return null;
  return <details className="task-projects">
    <summary>{ko ? '함께 참고할 프로젝트' : 'Related projects'} · {selected.length}/20</summary>
    {projects.value.map(({ id, name, path }) => <label key={id} title={path}>
      <input type="checkbox" checked={selected.includes(id)} disabled={disabled || (selected.length >= 20 && !selected.includes(id))}
        onChange={e => onChange(e.target.checked ? [...selected, id] : selected.filter(item => item !== id))} />
      {name}
    </label>)}
  </details>;
}

type Reference = { project_id: string; project_name: string; id: string; title: string; revision: number; excerpt: string; truncated: boolean };

export function ProjectReferences({ context }: { context: unknown }) {
  const ko = useLanguage().language === 'ko';
  if (!context || typeof context !== 'object') return null;
  const sources = context as { upstream_sources?: Reference[]; related_sources?: Reference[] };
  return <>{[sources.upstream_sources, sources.related_sources].map((group, i) =>
    group?.length ? <details key={i}>
      <summary>{i === 0 ? (ko ? '상위 프로젝트 기준 자료' : 'Upstream references') : (ko ? '관련 프로젝트 자료' : 'Related references')} · {group.length}</summary>
      {group.map(ref => <article className="project-reference" key={ref.id}>
        <small>{ref.project_name} · v{ref.revision}</small>
        <strong>{ref.title}</strong>
        <p>{ref.excerpt}{ref.truncated && '…'}</p>
      </article>)}
    </details> : null
  )}</>;
}
