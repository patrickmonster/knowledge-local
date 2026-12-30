import { useCallback } from 'react';
import { dispatch } from '../api';
import { ErrorText, Loading, Modal, useResource } from '../components/ui';
import { useLanguage } from '../i18n';

export function SourcePreview({ projectId, path, line, close }: { projectId: string; path: string; line?: number; close: () => void }) {
  const { t } = useLanguage();
  const read = useCallback(() => dispatch('get_file_context', { project_id: projectId, path, line, limit: 8 }), [line, path, projectId]);
  const sources = useResource(read);
  return <Modal title={t('sourceView')} onClose={close} className="wide-modal">
    <code className="code-path">{path}{line ? `:${line}` : ''}</code>
    {sources.loading && <Loading />}
    <ErrorText error={sources.error} onRetry={sources.refresh} />
    {sources.value && (sources.value.chunks.length ? <div className="source-chunks">{sources.value.chunks.map((chunk) =>
      <section className="setting-row-text" key={chunk.id}><strong>{chunk.title}</strong><small>{chunk.line}{chunk.end_line && chunk.end_line !== chunk.line ? `–${chunk.end_line}` : ''}</small><pre className="source-snippet">{chunk.body}</pre></section>
    )}</div> : <p className="list-empty">{t('noResults')}</p>)}
  </Modal>;
}
