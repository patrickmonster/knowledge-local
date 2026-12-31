import { useCallback, useState } from 'react';
import { dispatch, errorMessage } from '../api';
import { ErrorText, Loading, useActions, useExternalChanges, useResource } from '../components/ui';
import type { AttachmentData } from './knowledgeApi';
import { useKnowledgeLanguage } from './knowledgeLanguage';

function encode(bytes: Uint8Array) {
  let binary = '';
  for (let offset = 0; offset < bytes.length; offset += 32768) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + 32768));
  }
  return btoa(binary);
}

export function Attachments({ projectId, ownerId, ownerKind }: {
  projectId: string; ownerId: string; ownerKind: 'document' | 'issue';
}) {
  const text = useKnowledgeLanguage();
  const { confirm, notice } = useActions();
  const [visible, setVisible] = useState(false);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<AttachmentData>();
  const owner = { project_id: projectId, owner_id: ownerId, owner_kind: ownerKind };
  const read = useCallback(() => dispatch('list_attachments', {
    project_id: projectId, owner_id: ownerId, owner_kind: ownerKind,
  }), [projectId, ownerId, ownerKind]);
  const files = useResource(read, visible);
  const storage = useResource(useCallback(() => dispatch('attachment_storage', { project_id: projectId }), [projectId]), visible);
  const refresh = () => { files.refresh(); storage.refresh(); };
  useExternalChanges(refresh);
  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError('');
    try { await action(); } catch (reason) { setError(errorMessage(reason)); } finally { setBusy(false); }
  };
  const get = (id: string) => dispatch('download_attachment', { ...owner, id });
  return <details className="knowledge-panel" onToggle={(event) => setVisible(event.currentTarget.open)}>
    <summary>{text('Attachments', '첨부 파일')} {files.value?.length ? `(${files.value.length})` : ''}</summary>
    {files.value?.length ? <small>{text('Storage used', '사용 용량')} · {files.value.reduce((sum, file) => sum + file.size, 0).toLocaleString()} B</small> : null}
    {storage.value && <p><small>{text('Project attachments', '프로젝트 첨부')} · {storage.value.count.toLocaleString()} · {storage.value.bytes.toLocaleString()} B</small></p>}
    <label className="field"><span>{text('Upload file', '파일 올리기')}</span>
      <input type="file" disabled={busy} accept={ownerKind === 'issue' ? 'image/png,image/jpeg,image/gif,image/webp' : '.png,.jpg,.jpeg,.gif,.webp,.css,.txt,.md,.sql,.csv,.json'}
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = '';
          if (file) void run(async () => {
            if (file.size > 8 * 1024 * 1024) throw new Error(text('Choose a file up to 8 MiB.', '8 MiB 이하 파일을 선택하세요.'));
            await dispatch('upload_attachment', { ...owner, name: file.name, data_base64: encode(new Uint8Array(await file.arrayBuffer())) });
            refresh();
          });
        }} />
    </label>
    <ErrorText error={error || files.error} onRetry={files.error ? files.refresh : undefined} />
    {files.loading && <Loading />}
    {files.value?.map((file) => <div className="knowledge-file" key={file.id}>
      <strong>{file.name}</strong><small>{file.size.toLocaleString()} B · {file.mime}</small>
      <div className="knowledge-actions">
        <button className="text-button" disabled={busy} onClick={() => void run(async () => setPreview(await get(file.id)))}>{text('Preview', '미리보기')}</button>
        <button className="text-button" disabled={busy} onClick={() => void run(async () => {
          const item = await get(file.id);
          const bytes = Uint8Array.from(atob(item.data_base64), (character) => character.charCodeAt(0));
          const url = URL.createObjectURL(new Blob([bytes], { type: 'application/octet-stream' }));
          const anchor = document.createElement('a');
          anchor.href = url;
          anchor.download = item.name;
          anchor.click();
          setTimeout(() => URL.revokeObjectURL(url), 30_000);
        })}>{text('Download', '다운로드')}</button>
        <button className="text-button" disabled={busy} onClick={() => void run(async () => {
          const result = await dispatch('reextract_attachment', { ...owner, id: file.id });
          setPreview((current) => current?.id === file.id ? { ...current, ...result } : current);
          refresh();
          notice(result.extracted_text === null ? text('No text to extract', '추출할 텍스트가 없습니다') : text('Text extracted', '텍스트를 추출했습니다'));
        })}>{text('Re-extract', '다시 추출')}</button>
        <button className="text-button" disabled={busy} onClick={() => void run(async () => {
          if (!await confirm({ title: text('Delete attachment?', '첨부 파일을 삭제할까요?'), description: file.name, action: text('Delete', '삭제'), danger: true })) return;
          await dispatch('delete_attachment', { ...owner, id: file.id });
          setPreview((current) => current?.id === file.id ? undefined : current);
          refresh();
        })}>{text('Delete', '삭제')}</button>
      </div>
      {file.mime === 'text/css' && <code>css={/\s/.test(file.name) ? `"${file.name}"` : file.name}</code>}
    </div>)}
    {preview && <div className="knowledge-file"><strong>{preview.name}</strong>
      {/^image\/(png|jpeg|gif|webp)$/.test(preview.mime) ? <img alt={preview.name} src={`data:${preview.mime};base64,${preview.data_base64}`} />
        : <pre>{preview.extracted_text}</pre>}
      <button className="text-button" onClick={() => setPreview(undefined)}>{text('Close preview', '미리보기 닫기')}</button>
    </div>}
  </details>;
}
